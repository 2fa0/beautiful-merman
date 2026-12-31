use beautiful_merman::*;
#[test]
fn draw_list_roundtrip() {
    let code = "flowchart LR\n A[Hello] --> B[World]";
    let opts = RenderOptions::with_theme(MermaidTheme::TokyoNightLight);
    let bytes = render_draw_list_binary(code, &opts).unwrap();
    assert!(bytes.starts_with(b"MDLB"));
    let list = merman::DrawList::from_binary(&bytes).unwrap();
    assert_eq!(list.family(), "flowchart");
    assert_eq!(bytes, render_draw_list_binary(code, &opts).unwrap());
    assert!(render_draw_list_binary(code, &opts.clone().max_nodes(Some(1))).is_err());
    assert!(render_draw_list_binary(code, &opts.max_svg_bytes(Some(32))).is_err());
    assert!(list.viewport().width > 0.);
}

#[test]
fn semantic_policy_is_part_of_cache_identity() {
    let source = "json\n{\"name\":\"merman\"}";
    let opts = RenderOptions::default();
    assert!(render_mermaid(source, &opts).is_ok());
    let legacy = opts.compatibility(CompatibilityPolicy::Mermaid12);
    assert!(render_mermaid(source, &legacy).is_err());
}

#[test]
#[cfg(feature = "fast")]
fn shoal_curves_change_the_path() {
    let src = "flowchart LR\n A-->B & C --> D";
    let path = |curve| {
        let d = render_mermaid(
            src,
            &RenderOptions::default()
                .layout(FlowchartLayout::Shoal)
                .curve(curve),
        )
        .unwrap();
        d.svg()
            .split("<path ")
            .find(|p| p.split('>').next().unwrap().contains("flowchart-link"))
            .unwrap()
            .split('"')
            .nth(1)
            .unwrap()
            .to_string()
    };
    assert_ne!(path(EdgeCurve::Step), path(EdgeCurve::Basis));
    for name in ["bump-x", "bumpY", "catmull-rom"] {
        assert!(path(EdgeCurve::from_name(name).unwrap()).contains('C'));
    }
}
