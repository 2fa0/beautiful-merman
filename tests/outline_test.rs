//! Text outlining: an outlined diagram draws the same picture with no `<text>` left, and the
//! cases that would silently lose a label are refused instead.

#![cfg(feature = "png")]

use beautiful_merman::{
    MermaidTheme, OutlineError, OutlineOptions, RenderOptions, RenderedDiagram, SvgColorMode,
    render_mermaid_uncached,
};

/// A diagram whose labels are Chinese, the case a device without a CJK face cannot draw.
const CHINESE: &str = "flowchart LR\n  A[用户输入] -->|校验| B[核心引擎] --> C[渲染输出]";

fn render(source: &str) -> RenderedDiagram {
    render_mermaid_uncached(source, &RenderOptions::with_theme(MermaidTheme::ZincLight))
        .expect("diagram renders")
}

#[test]
fn unassigned_codepoint_is_not_a_valid_outline() {
    let d = render("flowchart LR\nA[\"Text \u{0378}\"]");
    assert!(matches!(
        d.to_outlined_svg(),
        Err(OutlineError::MissingGlyphs { .. })
    ));
}

#[test]
fn readable_non_font_is_rejected_by_both_exports() {
    let d = render("flowchart LR\nA-->B");
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let opts = OutlineOptions::default().with_font_files([file]);
    assert!(matches!(
        d.to_outlined_svg_with(&opts),
        Err(OutlineError::FontFile { .. })
    ));
    let opts = beautiful_merman::PngOptions::default().with_font_files([file]);
    assert!(matches!(
        d.to_png_with(1.0, &opts),
        Err(beautiful_merman::PngError::FontFile { .. })
    ));
}

struct Decoded {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn decode(bytes: &[u8]) -> Decoded {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("valid PNG header");
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).expect("valid PNG data");
    rgba.truncate(info.buffer_size());
    Decoded {
        width: info.width,
        height: info.height,
        rgba,
    }
}

/// How many pixels differ by more than `tolerance` in any channel.
fn differing_pixels(a: &Decoded, b: &Decoded, tolerance: u8) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height), "same canvas");
    let (left, _) = a.rgba.as_chunks::<4>();
    let (right, _) = b.rgba.as_chunks::<4>();
    left.iter()
        .zip(right.iter())
        .filter(|(left, right)| {
            left.iter()
                .zip(right.iter())
                .any(|(l, r)| l.abs_diff(*r) > tolerance)
        })
        .count()
}

#[test]
fn outlining_replaces_text_with_paths() {
    let diagram = render(CHINESE);
    assert!(
        diagram.svg().contains("<text"),
        "the source render has text"
    );

    let outlined = diagram.to_outlined_svg().expect("outlining succeeds");

    assert!(!outlined.contains("<text"), "no text is left to resolve");
    assert!(outlined.contains("<path"), "the labels became paths");
}

#[test]
fn an_outlined_diagram_draws_the_same_picture() {
    let diagram = render(CHINESE);
    let outlined = diagram.to_outlined_svg().expect("outlining succeeds");
    let outlined_diagram =
        RenderedDiagram::new(outlined, diagram.width(), diagram.height()).expect("valid diagram");

    let before = decode(&diagram.to_png(1.0).expect("PNG of the original"));
    let after = decode(&outlined_diagram.to_png(1.0).expect("PNG of the outline"));

    assert_eq!(
        (before.width, before.height),
        (after.width, after.height),
        "the canvas is unchanged"
    );
    // Same renderer, same glyph outlines: an antialiasing difference on a few edge pixels is
    // the only acceptable difference, a lost label is not.
    let differing = differing_pixels(&before, &after, 8);
    let total = (before.width * before.height) as usize;
    assert!(
        differing * 200 <= total,
        "{differing} of {total} pixels differ, which is more than antialiasing"
    );
}

#[test]
fn an_outlined_diagram_still_carries_its_chinese_labels() {
    let diagram = render(CHINESE);
    let outlined = diagram.to_outlined_svg().expect("outlining succeeds");
    let outlined_diagram =
        RenderedDiagram::new(outlined, diagram.width(), diagram.height()).expect("valid diagram");

    // Ink the labels would have drawn: an outlined diagram whose text was dropped would be
    // indistinguishable from one that never had labels.
    let decoded = decode(&outlined_diagram.to_png(1.0).expect("PNG"));
    let (pixels, _) = decoded.rgba.as_chunks::<4>();
    let inked = pixels
        .iter()
        .filter(|pixel| pixel[3] > 0 && pixel[0] < 128)
        .count();
    assert!(inked > 0, "the outlined diagram draws its labels");
}

#[test]
fn a_transparent_diagram_stays_transparent() {
    let options = RenderOptions::with_theme(MermaidTheme::ZincLight).transparent(true);
    let diagram = render_mermaid_uncached(CHINESE, &options).expect("diagram renders");
    let outlined = diagram.to_outlined_svg().expect("outlining succeeds");
    let outlined_diagram =
        RenderedDiagram::new(outlined, diagram.width(), diagram.height()).expect("valid diagram");

    let decoded = decode(&outlined_diagram.to_png(1.0).expect("PNG"));
    let (pixels, _) = decoded.rgba.as_chunks::<4>();
    assert_eq!(pixels[0][3], 0, "the corner stays transparent");
    assert!(
        pixels.iter().any(|pixel| pixel[3] > 0),
        "the diagram itself is drawn"
    );
}

#[test]
fn every_diagram_family_outlines() {
    let sources = [
        ("flowchart", "flowchart LR\n  A[Start] -->|Yes| B{Done}"),
        (
            "sequence",
            "sequenceDiagram\n  Alice->>Bob: 你好\n  Bob-->>Alice: 收到",
        ),
        (
            "class",
            "classDiagram\n  class Order {\n    +String id\n    +total() Decimal\n  }",
        ),
        (
            "state",
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Done : finish",
        ),
        (
            "er",
            "erDiagram\n  USER ||--o{ ORDER : places\n  USER {\n    uuid id PK\n  }",
        ),
        ("mindmap", "mindmap\n  root((Root))\n    Themes\n    Engine"),
        (
            "xychart",
            "xychart-beta\n  title \"月度活跃\"\n  x-axis [一月, 二月]\n  y-axis 0 --> 50\n  bar [12, 41]",
        ),
    ];

    for (name, source) in sources {
        let diagram = render(source);
        let outlined = diagram
            .to_outlined_svg()
            .unwrap_or_else(|err| panic!("{name} should outline: {err}"));
        assert!(!outlined.contains("<text"), "{name} still has text");
        assert!(outlined.contains("<path"), "{name} has no paths");
    }
}

#[test]
fn a_diagram_with_css_variables_is_refused() {
    let options = RenderOptions::with_theme(MermaidTheme::ZincLight)
        .color_mode(SvgColorMode::CssVars)
        .transparent(true);
    let diagram = render_mermaid_uncached(CHINESE, &options).expect("diagram renders");

    assert_eq!(
        diagram.to_outlined_svg(),
        Err(OutlineError::CssVariables),
        "unresolved colors would silently drop fills"
    );
}

#[test]
fn a_missing_font_file_is_reported_with_its_path() {
    let options =
        OutlineOptions::default().with_font_files(["/nonexistent/beautiful-merman-test.ttf"]);
    let diagram = render(CHINESE);

    match diagram.to_outlined_svg_with(&options) {
        Err(OutlineError::FontFile { path, .. }) => {
            assert_eq!(
                path,
                std::path::Path::new("/nonexistent/beautiful-merman-test.ttf")
            );
        }
        other => panic!("expected a font file error, got {other:?}"),
    }
}
