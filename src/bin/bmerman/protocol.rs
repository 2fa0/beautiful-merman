//! The JSON and NDJSON protocol: one request in, one response out, the same shape in both
//! modes. One-shot and worker share request decoding and error mapping so a caller cannot get
//! different answers from the same request depending on how it was sent.

use std::io::{self, BufRead, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

use beautiful_merman::diagnostic::resolve_failure_diagnostic;
use beautiful_merman::engine::{RenderFailure, render_mermaid_shared_controlled_diagnosed};
use beautiful_merman::{
    EdgeCurve, FlowchartLayout, MermaidTheme, OperationControl, RenderError, RenderOptionOverrides,
    RenderOptions, SvgColorMode, from_shiki_theme_json,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

// Serde also accepts positional arrays for structs. In particular, [42] would
// otherwise be consumed as a cancel frame without sending a reply.
fn decode_object<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(serde::de::Error::custom("expected a JSON object"));
    }
    serde_json::from_slice(bytes)
}

fn present_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Box<RawValue>>, D::Error> {
    let id = Box::<RawValue>::deserialize(d)?;
    // Multi-line one-shot requests can contain pretty-printed object IDs.
    // Keep number and string tokens verbatim while preserving one-line output.
    if id.get().contains(['\r', '\n']) {
        return RawValue::from_string(id.get().replace(['\r', '\n'], " "))
            .map(Some)
            .map_err(serde::de::Error::custom);
    }
    Ok(Some(id))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRequestJson {
    /// Echoed back exactly as it arrived: kept as raw JSON so a 64-bit identifier is never
    /// rounded through a float, and a string stays a string.
    #[serde(default, deserialize_with = "present_id")]
    pub id: Option<Box<RawValue>>,
    pub code: String,
    pub protocol_version: Option<u32>,
    pub output: Option<String>,
    pub timeout_ms: Option<u64>,
    pub svg_profile: Option<String>,
    pub compatibility: Option<String>,
    pub format: Option<String>,
    pub budget: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
    /// Ask for machine-readable failures: an unknown theme is an error instead of silently
    /// falling back, and failures carry an `errorCode` (plus a position when it maps).
    #[serde(default)]
    pub strict: Option<bool>,
    #[serde(default)]
    pub transparent: Option<bool>,
    #[serde(default)]
    pub padding: Option<f32>,
    #[serde(default)]
    pub node_spacing: Option<f32>,
    #[serde(default)]
    pub layer_spacing: Option<f32>,
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub curve: Option<String>,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub custom_css: Option<String>,
    #[serde(default)]
    pub stroke_width: Option<f32>,
    #[serde(default)]
    pub border_radius: Option<f32>,
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub bg: Option<String>,
    #[serde(default)]
    pub fg: Option<String>,
    #[serde(default)]
    pub line: Option<String>,
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub muted: Option<String>,
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub border: Option<String>,
    /// Hover tooltips on native XY charts.
    #[serde(default)]
    pub interactive: Option<bool>,
    /// Emit CSS variables instead of resolved hex (browser-only; PNG rejects it).
    #[serde(default)]
    pub css_vars: Option<bool>,
    /// Draw every label as paths, so the viewer needs no fonts of its own.
    #[serde(default)]
    pub outline_text: Option<bool>,
    /// A VS Code / Shiki theme: either the theme object or its JSON text.
    #[serde(default)]
    pub shiki_theme: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderResponseJson {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Box<RawValue>>,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

impl RenderResponseJson {
    fn success(
        id: Option<Box<RawValue>>,
        diagram: &beautiful_merman::RenderedDiagram,
        raw: bool,
        svg: &str,
    ) -> Self {
        Self {
            id,
            ok: true,
            data_uri: (!raw).then(|| beautiful_merman::svg::encode_svg_data_uri(svg)),
            svg: raw.then(|| svg.to_owned()),
            width: Some(diagram.width()),
            height: Some(diagram.height()),
            error: None,
            error_code: None,
            line: None,
            column: None,
        }
    }

    fn failure(
        id: Option<Box<RawValue>>,
        error: String,
        error_code: Option<String>,
        line: Option<u32>,
        column: Option<u32>,
    ) -> Self {
        Self {
            id,
            ok: false,
            data_uri: None,
            svg: None,
            width: None,
            height: None,
            error: Some(error),
            error_code,
            line,
            column,
        }
    }

    /// A request that never reached the renderer: its `id` is unknown, only `errorCode` is.
    fn invalid_json(err: &serde_json::Error) -> Self {
        Self::failure(
            None,
            format!("Invalid JSON request: {err}"),
            Some("invalid_json".to_string()),
            None,
            None,
        )
    }
}

/// The error code and position a strict request gets for a failed render.
fn strict_failure(
    code: &str,
    failure: RenderFailure,
    control: &OperationControl,
) -> (Option<String>, Option<u32>, Option<u32>) {
    let named = |name: &str| Some(name.to_string());
    match &failure.error {
        RenderError::EmptySource => (named("empty_source"), None, None),
        RenderError::NoDiagramDetected => (named("no_diagram"), None, None),
        RenderError::SourceTooLarge { .. }
        | RenderError::OutputTooLarge { .. }
        | RenderError::TooLarge(_) => (named("too_large"), None, None),
        RenderError::Timeout | RenderError::Cancelled => (named("render_cancelled"), None, None),
        // The CLI renders synchronously and never queues; these can only arrive from a host
        // that reused the structured error, and they describe a busy scheduler.
        RenderError::QueueFull { .. } | RenderError::QueueTimeout { .. } => {
            (named("queue_busy"), None, None)
        }
        RenderError::Engine(_) => {
            match resolve_failure_diagnostic(code, &failure.error, failure.diagnostic, control) {
                Some(diagnostic) => (
                    diagnostic.code.or_else(|| named("render_error")),
                    diagnostic.line,
                    diagnostic.column,
                ),
                None => (named("render_error"), None, None),
            }
        }
        // `RenderError` is `#[non_exhaustive]`: a failure added later still gets a stable code
        // instead of breaking this match.
        _ => (named("render_error"), None, None),
    }
}

/// Renders one decoded request into one response.
pub fn handle_request(req: RenderRequestJson) -> RenderResponseJson {
    controlled(req, OperationControl::new())
}
const VERSION: u32 = 1;
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
pub fn capabilities() -> serde_json::Value {
    serde_json::json!({
        "version":env!("CARGO_PKG_VERSION"),"protocolVersion":VERSION,
        "outputs":["dataUri","svg"],"formats":["svg","mdlb"],
        "svgProfiles": if cfg!(feature="png"){vec!["web","native","portable"]}else{vec!["web","native"]},
        "outlineText":cfg!(feature="png"),"cancel":true,
        "maxRequestBytes":MAX_PROTOCOL_LINE_BYTES,"maxResponseBytes":MAX_RESPONSE_BYTES,
        "maxTimeoutMs":super::args::RENDER_TIMEOUT.as_millis()
    })
}
fn controlled(req: RenderRequestJson, control: OperationControl) -> RenderResponseJson {
    let limit = super::args::RENDER_TIMEOUT;
    let timeout = req
        .timeout_ms
        .map(std::time::Duration::from_millis)
        .unwrap_or(limit)
        .min(limit);
    let control = control.with_deadline(timeout);
    isolate_request(req, |req| {
        let resp = process_request(req, &control);
        if resp.ok && control.checkpoint().is_err() {
            return RenderResponseJson::failure(
                resp.id,
                "Render cancelled".into(),
                Some("render_cancelled".into()),
                None,
                None,
            );
        }
        resp
    })
}

fn isolate_request(
    req: RenderRequestJson,
    process: impl FnOnce(RenderRequestJson) -> RenderResponseJson,
) -> RenderResponseJson {
    let id = req.id.clone();
    let strict = req.strict.unwrap_or(false);
    catch_unwind(AssertUnwindSafe(|| process(req))).unwrap_or_else(|_| {
        RenderResponseJson::failure(
            id,
            "Mermaid renderer panicked while processing diagram".into(),
            strict.then(|| "renderer_panic".into()),
            None,
            None,
        )
    })
}

fn process_request(mut req: RenderRequestJson, control: &OperationControl) -> RenderResponseJson {
    let invalid = |code: &str, msg: &str| {
        RenderResponseJson::failure(req.id.clone(), msg.into(), Some(code.into()), None, None)
    };
    if req.protocol_version.is_some_and(|v| v != VERSION) {
        return invalid("unsupported_protocol", "Expected protocolVersion 1");
    }
    let raw = match req.output.as_deref() {
        None | Some("dataUri") => false,
        Some("svg") => true,
        _ => return invalid("unknown_output", "Expected dataUri or svg"),
    };
    match req.svg_profile.as_deref() {
        None | Some("web") => {}
        Some(profile @ ("native" | "portable")) => {
            if req.interactive == Some(true)
                || req.css_vars == Some(true)
                || req.custom_css.is_some()
            {
                return invalid(
                    "profile_conflict",
                    "Native profiles require resolved colors, static SVG and no custom CSS",
                );
            }
            if profile == "portable" {
                req.outline_text = Some(true)
            }
        }
        _ => return invalid("unknown_svg_profile", "Expected web, native or portable"),
    }
    let id = req.id;
    let budget = match super::args::parse_budget(req.budget.as_deref().unwrap_or("default")) {
        Ok(budget) => budget,
        Err(message) => {
            return RenderResponseJson::failure(
                id,
                message,
                Some("invalid_budget".into()),
                None,
                None,
            );
        }
    };

    let strict = req.strict.unwrap_or(false);

    let theme = match req.theme.as_deref() {
        // Strict mode reports a typo instead of quietly rendering the default theme.
        Some(raw) if strict => match MermaidTheme::from_name(raw) {
            Some(theme) => theme,
            None => {
                return RenderResponseJson::failure(
                    id,
                    format!("Unknown theme `{raw}`"),
                    Some("unknown_theme".to_string()),
                    None,
                    None,
                );
            }
        },
        Some(raw) => MermaidTheme::from_str_lossy(raw),
        None => MermaidTheme::Default,
    };
    let mut options = RenderOptions::with_theme(theme)
        .limits(super::args::limits(budget))
        .transparent(req.transparent.unwrap_or(false))
        .interactive(req.interactive.unwrap_or(false))
        .color_mode(if req.css_vars.unwrap_or(false) {
            SvgColorMode::CssVars
        } else {
            SvgColorMode::Resolved
        });

    if let Some(theme_json) = req.shiki_theme {
        // A theme object arrives as JSON; a string is the theme's own JSON text.
        // Apply it before explicit slot overrides so callers can tint individual colors on top.
        let json = match &theme_json {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        match from_shiki_theme_json(&json) {
            Ok(colors) => options = options.colors(colors),
            Err(err) => {
                return RenderResponseJson::failure(
                    id,
                    format!("Invalid Shiki theme: {err}"),
                    strict.then(|| "invalid_shiki_theme".to_string()),
                    None,
                    None,
                );
            }
        }
    }

    let layout = match req.layout.as_deref() {
        Some(raw) if strict => match FlowchartLayout::from_name(raw) {
            Some(layout) => Some(layout),
            None => {
                return RenderResponseJson::failure(
                    id,
                    format!("Unknown layout `{raw}`"),
                    Some("unknown_layout".to_string()),
                    None,
                    None,
                );
            }
        },
        Some(raw) => FlowchartLayout::from_name(raw),
        None => None,
    };
    let curve = match req.curve.as_deref() {
        Some(raw) if strict => match EdgeCurve::from_name(raw) {
            Some(curve) => Some(curve),
            None => {
                return RenderResponseJson::failure(
                    id,
                    format!("Unknown curve `{raw}`"),
                    Some("unknown_curve".to_string()),
                    None,
                    None,
                );
            }
        },
        Some(raw) => EdgeCurve::from_name(raw),
        None => None,
    };

    // Shoal lays out with fixed spacing: accepting these fields next
    // to it would silently drop them, so the contradiction is reported in both modes.
    if layout == Some(FlowchartLayout::Shoal)
        && (req.node_spacing.is_some() || req.layer_spacing.is_some())
    {
        return RenderResponseJson::failure(
            id,
            "`layout: \"shoal\"` has fixed spacing, so `nodeSpacing` and `layerSpacing` would be ignored: use `layout: \"dagre\"` or `layout: \"auto\"`".to_string(),
            Some("layout_conflict".to_string()),
            None,
            None,
        );
    }

    let mut overrides = RenderOptionOverrides::default();
    overrides.bg = req.bg;
    overrides.fg = req.fg;
    overrides.line = req.line;
    overrides.accent = req.accent;
    overrides.muted = req.muted;
    overrides.surface = req.surface;
    overrides.border = req.border;
    overrides.font = req.font;
    overrides.padding = req.padding;
    overrides.node_spacing = req.node_spacing;
    overrides.layer_spacing = req.layer_spacing;
    overrides.layout = layout;
    overrides.curve = curve;
    overrides.custom_css = req.custom_css;
    overrides.stroke_width = req.stroke_width;
    overrides.border_radius = req.border_radius;
    overrides.font_size = req.font_size;

    let mut options = options.with_overrides(overrides);
    if let Some(raw) = req.compatibility {
        let Ok(policy) = raw.parse() else {
            return RenderResponseJson::failure(
                id,
                "Expected v12 or v13".into(),
                Some("unknown_compatibility".into()),
                None,
                None,
            );
        };
        options.compatibility = policy;
    }
    match req.format.as_deref() {
        None | Some("svg") => {}
        Some("mdlb" | "draw-list-bin") => {
            if raw
                || req.padding.is_some()
                || req.stroke_width.is_some()
                || req.border_radius.is_some()
                || options.svg_style.custom_css.is_some()
                || req.svg_profile.is_some()
                || req.outline_text == Some(true)
                || req.css_vars == Some(true)
                || req.interactive == Some(true)
            {
                return RenderResponseJson::failure(
                    id,
                    "MDLB cannot use SVG-only options".into(),
                    Some("format_conflict".into()),
                    None,
                    None,
                );
            }
            return match beautiful_merman::engine::render_draw_list_binary_controlled_diagnosed(
                &req.code, &options, control,
            ) {
                Ok(bytes) => RenderResponseJson {
                    id,
                    ok: true,
                    svg: None,
                    data_uri: Some(format!(
                        "data:application/octet-stream;base64,{}",
                        beautiful_merman::svg::encode_base64(&bytes)
                    )),
                    width: None,
                    height: None,
                    error: None,
                    error_code: None,
                    line: None,
                    column: None,
                },
                Err(e) if strict => {
                    let message = e.error.to_string();
                    let (code, line, column) = strict_failure(&req.code, e, control);
                    RenderResponseJson::failure(id, message, code, line, column)
                }
                Err(e) => RenderResponseJson::failure(
                    id,
                    e.error.to_string(),
                    Some("draw_list_failed".into()),
                    None,
                    None,
                ),
            };
        }
        Some(_) => {
            return RenderResponseJson::failure(
                id,
                "Expected svg or mdlb".into(),
                Some("unknown_format".into()),
                None,
                None,
            );
        }
    }

    // A build without the rasterizer stack cannot outline, and a caller that asked for it
    // should learn that from a stable code rather than from an SVG whose labels are missing.
    if req.outline_text.unwrap_or(false) && !cfg!(feature = "png") {
        return RenderResponseJson::failure(
            id,
            "this build cannot outline text: rebuild with `--features cli,png`".to_string(),
            Some("outline_unsupported".to_string()),
            None,
            None,
        );
    }
    if req.outline_text == Some(true) && req.css_vars == Some(true) {
        return RenderResponseJson::failure(
            id,
            "outlineText requires resolved colors and cannot be combined with cssVars".into(),
            Some("outline_conflict".into()),
            None,
            None,
        );
    }
    // Outlining re-serializes the document through usvg, which keeps what a rasterizer draws
    // and nothing else: the hover tooltips `interactive` adds would disappear silently.
    if req.outline_text.unwrap_or(false) && req.interactive.unwrap_or(false) {
        return RenderResponseJson::failure(
            id,
            "`outlineText` and `interactive` cannot be combined: outlining drops the hover tooltips"
                .to_string(),
            Some("outline_conflict".to_string()),
            None,
            None,
        );
    }

    match render_mermaid_shared_controlled_diagnosed(&req.code, &options, control) {
        Ok(diagram) => {
            let outlined;
            let svg = if req.outline_text.unwrap_or(false) {
                outlined = match outline_diagram(&diagram) {
                    Ok(svg) => svg,
                    Err(message) => {
                        return RenderResponseJson::failure(
                            id,
                            message,
                            Some("outline_failed".into()),
                            None,
                            None,
                        );
                    }
                };
                &outlined
            } else {
                diagram.svg()
            };
            let fixed;
            let svg = if matches!(req.svg_profile.as_deref(), Some("native" | "portable")) {
                fixed = beautiful_merman::svg::native_viewport(svg);
                &fixed
            } else {
                svg
            };
            if let Err(err) = super::args::check_export_size(svg, &options.limits) {
                return RenderResponseJson::failure(
                    id,
                    err.to_string(),
                    Some("too_large".into()),
                    None,
                    None,
                );
            }
            RenderResponseJson::success(id, &diagram, raw, svg)
        }
        Err(failure) => {
            let message = failure.error.to_string();
            let (error_code, line, column) = if strict {
                strict_failure(&req.code, failure, control)
            } else {
                (None, None, None)
            };
            RenderResponseJson::failure(id, message, error_code, line, column)
        }
    }
}

/// The rendered diagram with its labels drawn as paths.
#[cfg(feature = "png")]
fn outline_diagram(diagram: &beautiful_merman::RenderedDiagram) -> Result<String, String> {
    diagram.to_outlined_svg().map_err(|err| err.to_string())
}

#[cfg(not(feature = "png"))]
fn outline_diagram(_diagram: &beautiful_merman::RenderedDiagram) -> Result<String, String> {
    Err("this build cannot outline text: rebuild with `--features cli,png`".to_string())
}

fn write_response(out: &mut impl Write, resp: &RenderResponseJson) -> io::Result<()> {
    let line = serde_json::to_vec(resp)?;
    if line.len() > MAX_RESPONSE_BYTES {
        let error = RenderResponseJson::failure(
            resp.id.clone(),
            "Response exceeds protocol limit".into(),
            Some("response_too_large".into()),
            None,
            None,
        );
        serde_json::to_writer(&mut *out, &error)?;
    } else {
        out.write_all(&line)?;
    }
    out.write_all(b"\n")?;
    out.flush()
}

/// Upper bound on one protocol request, in bytes.
///
/// Independent of the render budget. The limit applies to the
/// raw line, before JSON decoding, so it also bounds malformed input.
const MAX_PROTOCOL_LINE_BYTES: usize = 8 * 1024 * 1024;

/// One line read under the protocol limit.
enum BoundedLine {
    Line(Vec<u8>),
    /// The line outgrew [`MAX_PROTOCOL_LINE_BYTES`]; its bytes were read and dropped.
    TooLong,
    Eof,
}

/// Reads one newline-terminated line, stopping the buffered copy at `limit`.
///
/// `BufRead::read_until` grows its `Vec` to the size of the line, so a peer that sends a
/// multi-gigabyte request used to force the worker to hold all of it before the renderer could
/// report the source was too large. An over-long line is drained without being kept, so the
/// worker stays in sync and the next request is still readable.
fn read_bounded_line(reader: &mut impl BufRead, limit: usize) -> io::Result<BoundedLine> {
    let mut line = Vec::new();
    let mut over_limit = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(match (over_limit, line.is_empty()) {
                (false, true) => BoundedLine::Eof,
                (true, _) => BoundedLine::TooLong,
                (false, false) => BoundedLine::Line(line),
            });
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let chunk_len = newline.unwrap_or(available.len());
        if !over_limit {
            if line.len() + chunk_len > limit {
                over_limit = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(&available[..chunk_len]);
            }
        }
        let consumed = chunk_len + usize::from(newline.is_some());
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(if over_limit {
                BoundedLine::TooLong
            } else {
                BoundedLine::Line(line)
            });
        }
    }
}

fn request_too_large() -> RenderResponseJson {
    RenderResponseJson::failure(
        None,
        format!("Request line exceeds the {MAX_PROTOCOL_LINE_BYTES}-byte protocol limit"),
        Some("request_too_large".to_string()),
        None,
        None,
    )
}

// A cancel frame has no reply of its own. Read ahead while the main thread renders.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancel {
    cancel: Box<RawValue>,
}

pub fn run_worker() -> io::Result<()> {
    use std::sync::{Arc, Mutex, mpsc};
    let active = Arc::new(Mutex::new(Vec::<(String, OperationControl)>::new()));
    let pending = active.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let reader = std::thread::spawn(move || -> io::Result<()> {
        let mut input = io::stdin().lock();
        loop {
            let request = match read_bounded_line(&mut input, MAX_PROTOCOL_LINE_BYTES)? {
                BoundedLine::Eof => return Ok(()),
                BoundedLine::TooLong => Err(request_too_large()),
                BoundedLine::Line(line) => match decode_object::<RenderRequestJson>(&line) {
                    Ok(req) => {
                        let control = OperationControl::new();
                        if let Some(id) = &req.id {
                            pending
                                .lock()
                                .unwrap()
                                .push((id.get().into(), control.clone()));
                        }
                        Ok((req, control))
                    }
                    Err(error) => {
                        if let Ok(frame) = decode_object::<Cancel>(&line) {
                            for (id, control) in pending.lock().unwrap().iter() {
                                if id == frame.cancel.get() {
                                    control.cancel();
                                }
                            }
                            continue;
                        }
                        Err(RenderResponseJson::invalid_json(&error))
                    }
                },
            };
            if tx.send(request).is_err() {
                return Ok(());
            }
        }
    });
    let mut out = io::BufWriter::new(io::stdout().lock());
    for request in rx {
        let resp = match request {
            Ok((req, control)) => {
                let identified = req.id.is_some();
                let response = controlled(req, control);
                if identified {
                    active.lock().unwrap().remove(0);
                }
                response
            }
            Err(error) => error,
        };
        write_response(&mut out, &resp)?;
    }
    reader
        .join()
        .map_err(|_| io::Error::other("worker input thread panicked"))?
}

/// One request from the whole of stdin, one response on stdout.
pub fn run_oneshot() -> io::Result<()> {
    // Bytes, not text: invalid UTF-8 has to come back as one JSON error line like broken JSON
    // does, instead of failing the read and printing nothing.
    // Read one byte past the limit: that is enough to tell an over-long request without
    // buffering the rest of it.
    let mut input = Vec::new();
    io::stdin()
        .take(MAX_PROTOCOL_LINE_BYTES as u64 + 1)
        .read_to_end(&mut input)?;
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let resp = if input.len() > MAX_PROTOCOL_LINE_BYTES {
        request_too_large()
    } else {
        match decode_object::<RenderRequestJson>(&input) {
            Ok(req) => handle_request(req),
            Err(err) => RenderResponseJson::invalid_json(&err),
        }
    };
    write_response(&mut out, &resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "png")]
    #[test]
    fn size_limit_applies_to_the_final_outline() {
        let req = serde_json::from_str(
            r#"{"code":"graph TD;A[Outlined label]","outlineText":true,"output":"svg"}"#,
        )
        .unwrap();
        let resp = handle_request(req);
        let svg = resp
            .svg
            .as_deref()
            .unwrap_or_else(|| panic!("expected outlined SVG response, got: {resp:?}"));
        let mut limits = super::super::args::limits(beautiful_merman::RenderBudget::Default);
        limits.max_svg_bytes = Some(svg.len());
        assert!(super::super::args::check_export_size(svg, &limits).is_ok());
        limits.max_svg_bytes = Some(svg.len() - 1);
        assert!(matches!(
            super::super::args::check_export_size(svg, &limits),
            Err(RenderError::OutputTooLarge { .. })
        ));
    }

    /// The response line for a request carrying `id` (raw JSON), as the protocol writes it.
    fn reply_with_id(id: &str) -> String {
        let request: RenderRequestJson = serde_json::from_str(&format!(
            "{{\"id\":{id},\"code\":\"flowchart LR\\nA-->B\"}}"
        ))
        .expect("request parses");
        let id = request.id;
        serde_json::to_string(&RenderResponseJson::failure(
            id,
            "boom".to_string(),
            None,
            None,
            None,
        ))
        .expect("response serializes")
    }

    #[test]
    fn a_panic_before_rendering_keeps_the_id_and_worker_alive() {
        let req = serde_json::from_str(r#"{"id":41,"code":"","strict":true}"#).unwrap();
        let response = isolate_request(req, |_| panic!("theme processing failed"));
        assert_eq!(response.error_code.as_deref(), Some("renderer_panic"));
        assert_eq!(response.id.unwrap().get(), "41");
        let next = serde_json::from_str(r#"{"id":42,"code":"flowchart LR\nA-->B"}"#).unwrap();
        let response = handle_request(next);
        assert!(response.ok);
        assert_eq!(response.id.unwrap().get(), "42");
    }

    /// §04 of the audit: identifiers beyond 2^53 used to be rounded to the same float, so two
    /// requests came back with one id. They are echoed verbatim now.
    #[test]
    fn large_integer_ids_come_back_verbatim() {
        for id in [
            "18446744073709551615",
            "18446744073709551617",
            "18446744073709551618",
            "-9223372036854775808",
        ] {
            let reply = reply_with_id(id);
            assert!(
                reply.contains(&format!("\"id\":{id}")),
                "id {id} must survive: {reply}"
            );
        }
    }

    #[test]
    fn string_ids_stay_strings() {
        let reply = reply_with_id("\"18446744073709551617\"");
        assert!(reply.contains("\"id\":\"18446744073709551617\""), "{reply}");
        let reply = reply_with_id("\"block-7\"");
        assert!(reply.contains("\"id\":\"block-7\""), "{reply}");
    }

    /// The same bytes drive both modes: broken UTF-8 is a parse error, not a dead pipe.
    #[test]
    fn invalid_utf8_and_broken_json_are_parse_errors() {
        for bytes in [&b"\xff"[..], &b"[1,2]"[..], &b"{}"[..]] {
            assert!(
                serde_json::from_slice::<RenderRequestJson>(bytes).is_err(),
                "{bytes:?} must be rejected"
            );
        }
        let request: RenderRequestJson =
            serde_json::from_slice("{\"code\":\"flowchart LR\\n  A-->B\"}".as_bytes())
                .expect("a valid request parses");
        assert!(request.id.is_none());
    }

    #[test]
    fn strict_failure_reports_render_cancelled_without_reparsing() {
        for err in [RenderError::Timeout, RenderError::Cancelled] {
            let failure = RenderFailure {
                error: err,
                diagnostic: None,
            };
            let (code, line, column) = strict_failure(
                "flowchart LR\n  A[unclosed",
                failure,
                &OperationControl::new(),
            );
            assert_eq!(code.as_deref(), Some("render_cancelled"));
            assert_eq!(line, None);
            assert_eq!(column, None);
        }
    }

    #[test]
    fn worker_error_followed_by_success_never_leaks_previous_diagnostic() {
        let err_json = serde_json::json!({
            "id": 1,
            "code": "\n\nflowchart LR\n  A[broken",
            "strict": true,
        });
        let err_req: RenderRequestJson =
            serde_json::from_value(err_json).expect("error request parses");
        let err_resp = handle_request(err_req);
        assert!(!err_resp.ok);
        assert_eq!(err_resp.line, Some(4));
        assert_eq!(err_resp.column, Some(4));
        assert!(err_resp.error_code.is_some());

        let ok_json = serde_json::json!({
            "id": 2,
            "code": "flowchart LR\n  A --> B",
            "strict": true,
        });
        let ok_req: RenderRequestJson = serde_json::from_value(ok_json).expect("ok request parses");
        let ok_resp = handle_request(ok_req);
        assert!(ok_resp.ok);
        assert!(ok_resp.error.is_none());
        assert!(ok_resp.error_code.is_none());
        assert!(ok_resp.line.is_none());
        assert!(ok_resp.column.is_none());
    }

    /// §6: a worker line over the protocol cap is drained without being kept, and the request
    /// after it is still read, so one malformed peer cannot desync the stream.
    #[test]
    fn an_over_long_line_is_drained_and_the_next_request_still_reads() {
        let mut input = vec![b'x'; 64];
        input.push(b'\n');
        input.extend_from_slice(b"{\"code\":\"flowchart LR\\nA-->B\"}\n");
        let mut reader = std::io::Cursor::new(input);

        assert!(matches!(
            read_bounded_line(&mut reader, 16).expect("read"),
            BoundedLine::TooLong
        ));
        match read_bounded_line(&mut reader, 1024).expect("read") {
            BoundedLine::Line(line) => assert!(line.starts_with(b"{"), "{line:?}"),
            _ => panic!("the next request must still be readable"),
        }
        assert!(matches!(
            read_bounded_line(&mut reader, 1024).expect("read"),
            BoundedLine::Eof
        ));
    }

    #[test]
    fn shoal_conflicts_return_layout_conflict_in_both_strict_and_lenient_modes() {
        for strict in [false, true] {
            for extra in [
                serde_json::json!({"nodeSpacing": 40}),
                serde_json::json!({"layerSpacing": 40}),
            ] {
                let mut payload = serde_json::json!({
                    "id": 7,
                    "code": "flowchart LR\n  A --> B",
                    "layout": "shoal",
                    "strict": strict,
                });
                for (k, v) in extra.as_object().unwrap() {
                    payload
                        .as_object_mut()
                        .unwrap()
                        .insert(k.clone(), v.clone());
                }
                let req: RenderRequestJson = serde_json::from_value(payload).unwrap();
                let resp = handle_request(req);
                assert!(!resp.ok, "strict={strict} extra={extra} must fail");
                assert_eq!(resp.error_code.as_deref(), Some("layout_conflict"));
                assert_eq!(resp.id.unwrap().get(), "7");
            }
        }
    }
}
