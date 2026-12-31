//! Text outlining behind the `png` feature: the same SVG with every `<text>` turned into paths.
//!
//! A native SVG renderer resolves `<text>` against the fonts the *viewing* device has. That is
//! fine on a desktop and wrong on a phone: iOS keeps its Chinese UI font out of the font
//! directories a rasterizer scans, so a renderer that finds no face for a character draws
//! nothing at all — Latin labels survive and CJK labels silently vanish.
//!
//! Outlining moves the font decision to the machine that renders the diagram. Every glyph
//! becomes a `<path>` taken from the fonts *this* host has, so the picture a device draws no
//! longer depends on the fonts it happens to ship.
//!
//! ```
//! use beautiful_merman::{MermaidTheme, RenderOptions, render_mermaid};
//!
//! let diagram = render_mermaid(
//!     "flowchart LR\n  A[输入] --> B[渲染]",
//!     &RenderOptions::with_theme(MermaidTheme::ZincLight),
//! )?;
//! let outlined = diagram.to_outlined_svg()?;
//! assert!(!outlined.contains("<text"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The output is `usvg`'s own serialization of the parsed document: CSS is resolved into
//! presentation attributes, `<style>` blocks are gone and the root carries plain `width` /
//! `height` instead of a `viewBox`. What it draws is what a `resvg`-backed viewer (NSH's
//! `<Image>`, a browser, this crate's own PNG export) drew before, minus the font lookup.
//!
//! Two things are refused rather than drawn wrong, because a silently missing label is worse
//! than a failed render: a character no installed face covers ([`OutlineError::MissingGlyphs`])
//! and a document whose text resolved to no face at all ([`OutlineError::NoFontForText`]).
//! Fonts come from the system; a host without a face for the diagram's labels adds font files
//! through [`OutlineOptions`].

use std::fmt;
use std::path::PathBuf;

use resvg::usvg;
use usvg::FontdbResolver;

use crate::engine::RenderedDiagram;
use crate::png::{font_resolver, svg_uses_css_variables, system_fonts};

/// How many distinct missing characters an error names before it stops collecting.
const MAX_MISSING_SAMPLES: usize = 8;

/// How text is outlined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutlineOptions {
    /// Extra font files, tried on top of the system fonts. For hosts whose system has no face
    /// for the diagram's labels.
    pub font_files: Vec<PathBuf>,
}

impl OutlineOptions {
    /// Adds font files, in the order they should be tried after the system fonts.
    pub fn with_font_files<I, P>(mut self, files: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        self.font_files = files.into_iter().map(Into::into).collect();
        self
    }
}

/// Why a diagram could not be outlined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineError {
    /// usvg could not parse the SVG this crate produced.
    InvalidSvg(String),
    /// An extra font file could not be read.
    FontFile { path: PathBuf, message: String },
    /// The SVG uses CSS variables or `color-mix()`, which usvg does not resolve.
    CssVariables,
    /// No installed face covers these characters; they would be dropped from the picture.
    MissingGlyphs { samples: Vec<String> },
    /// The document has text and no installed face resolved for any of it.
    NoFontForText,
}

impl fmt::Display for OutlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSvg(err) => write!(f, "outline parser rejected the SVG: {err}"),
            Self::FontFile { path, message } => {
                write!(f, "cannot load font `{}`: {message}", path.display())
            }
            Self::CssVariables => f.write_str(
                "outlining needs SvgColorMode::Resolved: usvg cannot resolve CSS variables or color-mix()",
            ),
            Self::MissingGlyphs { samples } => write!(
                f,
                "no installed font covers {} ({}); add a font file with OutlineOptions::with_font_files",
                samples
                    .iter()
                    .map(|sample| format!("`{sample}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                if samples.len() == 1 { "1 character" } else { "these characters" }
            ),
            Self::NoFontForText => f.write_str(
                "no installed font resolved for the diagram's text; add a font file with OutlineOptions::with_font_files",
            ),
        }
    }
}

impl std::error::Error for OutlineError {}

/// The system fonts plus `options.font_files`, or `None` when no extra file was asked for (the
/// cached system resolver is enough then).
fn database(options: &OutlineOptions) -> Result<Option<usvg::fontdb::Database>, OutlineError> {
    if options.font_files.is_empty() {
        return Ok(None);
    }
    let mut db = system_fonts().as_ref().clone();
    for path in &options.font_files {
        let bytes = std::fs::read(path).map_err(|err| OutlineError::FontFile {
            path: path.clone(),
            message: err.to_string(),
        })?;
        if !crate::png::load_font_bytes(&mut db, bytes) {
            return Err(OutlineError::FontFile {
                path: path.clone(),
                message: "no usable font faces".into(),
            });
        }
    }
    Ok(Some(db))
}

/// What the parsed tree says about its text.
#[derive(Default)]
struct TextScan {
    /// `<text>` elements usvg kept, which is zero when no face resolved for any of them.
    nodes: usize,
    /// Characters no face covers, in first-seen order.
    missing: Vec<String>,
}

fn scan(group: &usvg::Group, out: &mut TextScan) {
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => scan(child, out),
            usvg::Node::Text(text) => {
                out.nodes += 1;
                for span in text.layouted() {
                    for glyph in &span.positioned_glyphs {
                        // Glyph 0 is `.notdef`: the shaper found no face for this character and
                        // usvg drew nothing for it.
                        if glyph.id.0 == 0
                            && out.missing.len() < MAX_MISSING_SAMPLES
                            && !out.missing.contains(&glyph.text)
                        {
                            out.missing.push(glyph.text.clone());
                        }
                    }
                }
            }
            _ => {}
        }
        // Clip paths, masks, patterns and a text node's own outlines live outside `children`.
        node.subroots(|subroot| scan(subroot, out));
    }
}

impl RenderedDiagram {
    /// The diagram's SVG with every `<text>` replaced by the outlines of its glyphs.
    pub fn to_outlined_svg(&self) -> Result<String, OutlineError> {
        self.to_outlined_svg_with(&OutlineOptions::default())
    }

    /// [`Self::to_outlined_svg`] with extra font files, for hosts whose system has no font for
    /// the diagram's labels.
    pub fn to_outlined_svg_with(&self, options: &OutlineOptions) -> Result<String, OutlineError> {
        // Fail loudly: usvg would ignore `var()` / `color-mix()` and silently emit a diagram
        // with missing fills instead of an error.
        if svg_uses_css_variables(self.svg()) {
            return Err(OutlineError::CssVariables);
        }

        // A resolver built from extra fonts lives for this call; without extras the cached
        // system resolver is reused.
        let custom;
        let fonts = match database(options)? {
            Some(db) => {
                custom = FontdbResolver::new(move || db);
                &custom
            }
            None => font_resolver(),
        };
        let resolvers = usvg::Resolvers {
            font: fonts,
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(self.svg(), &usvg::Options::default(), &resolvers)
            .map_err(|err| OutlineError::InvalidSvg(err.to_string()))?;

        let mut scan_result = TextScan::default();
        scan(tree.root(), &mut scan_result);
        if !scan_result.missing.is_empty() {
            return Err(OutlineError::MissingGlyphs {
                samples: scan_result.missing,
            });
        }
        // usvg drops a `<text>` element outright when no face resolves for it, which would look
        // like a diagram that never had labels.
        if scan_result.nodes == 0 && self.svg().contains("<text") {
            return Err(OutlineError::NoFontForText);
        }

        Ok(tree.to_string(&write_options()))
    }
}

/// The serialization used for outlined output: text as paths, no indentation.
///
/// Coordinates keep usvg's default precision; the outline of a CJK glyph is a few hundred
/// numbers either way, and a truncated coordinate shows up as a visibly broken shape.
fn write_options() -> usvg::WriteOptions {
    usvg::WriteOptions {
        preserve_text: false,
        indent: usvg::Indent::None,
        ..usvg::WriteOptions::default()
    }
}
