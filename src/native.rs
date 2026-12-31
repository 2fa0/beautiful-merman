//! Replay supported MDLB scenes on the NSH Canvas. Reject a scene as a whole
//! when an operation is unsupported so the view can keep the complete SVG.
use crate::{RenderError, RenderLimits};
use merman::{DrawList, draw_list::*};
use nsh_core::{
    canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin},
    prelude::*,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    list: DrawList,
    nodes: Vec<Node>,
    pub bytes: usize,
    transparent: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Node {
    bounds: DrawBox,
    pub label: String,
    pub id: Option<String>,
}

fn color(c: DrawColor) -> Rgba {
    Rgba {
        r: (c.red / 255.) as f32,
        g: (c.green / 255.) as f32,
        b: (c.blue / 255.) as f32,
        a: c.alpha as f32,
    }
}

fn bounds(b: DrawBox) -> Bounds<Points> {
    Bounds {
        origin: point(px(b.x as f32), px(b.y as f32)),
        size: size(px(b.width as f32), px(b.height as f32)),
    }
}

fn shape(item: &DrawItem) -> Option<DrawBox> {
    match item {
        DrawItem::Rect { bounds, .. } => Some(*bounds),
        DrawItem::Circle {
            center: [x, y],
            radius: r,
            ..
        } => Some(DrawBox {
            x: x - r,
            y: y - r,
            width: r * 2.,
            height: r * 2.,
        }),
        DrawItem::Polygon { points, .. } => {
            let [mut x, mut y] = *points.first()?;
            let (mut right, mut bottom) = (x, y);
            for &[a, b] in points {
                x = x.min(a);
                y = y.min(b);
                right = right.max(a);
                bottom = bottom.max(b);
            }
            Some(DrawBox {
                x,
                y,
                width: right - x,
                height: bottom - y,
            })
        }
        _ => None,
    }
}

impl Scene {
    pub fn new(list: DrawList, bytes: usize, transparent: bool) -> Option<Self> {
        let v = list.viewport().view_box;
        if !(v.width > 0. && v.height > 0.) || !list.edge_layers().paths.is_empty() {
            return None;
        }
        let mut nodes = Vec::<Node>::new();
        for g in list.groups() {
            if g.effects.is_some() {
                return None;
            }
            let start = nodes.len();
            for item in &g.items {
                match item {
                    DrawItem::Path(path)
                        if path.start_marker.is_none()
                            && path.end_marker.is_none()
                            && !path
                                .commands
                                .iter()
                                .any(|cmd| matches!(cmd, DrawPathCommand::ArcTo { .. })) => {}
                    DrawItem::Text(_)
                    | DrawItem::Rect { .. }
                    | DrawItem::Polygon { .. }
                    | DrawItem::Circle { .. } => {}
                    _ => return None,
                }
                if g.role == DrawRole::Node {
                    if let Some(bounds) = shape(item) {
                        nodes.push(Node {
                            bounds,
                            label: String::new(),
                            id: g.id.clone(),
                        });
                    } else if let DrawItem::Text(t) = item
                        && nodes.len() > start
                    {
                        let node = nodes.last_mut()?;
                        if !node.label.is_empty() {
                            node.label.push(' ');
                        }
                        node.label.push_str(&t.text);
                    }
                }
            }
        }
        Some(Self {
            list,
            nodes,
            bytes,
            transparent,
        })
    }

    pub fn check_limits(&self, limits: &RenderLimits) -> Result<(), RenderError> {
        if let Some(limit) = limits.max_svg_bytes
            && self.bytes > limit
        {
            return Err(RenderError::OutputTooLarge {
                bytes: self.bytes,
                limit,
            });
        }
        let v = self.list.viewport();
        crate::engine::check_canvas(v.width as f32, v.height as f32, limits)
    }

    fn transform(&self, (w, h): (f32, f32)) -> (f32, f32, f32) {
        let v = self.list.viewport().view_box;
        let scale = (w / v.width as f32).min(h / v.height as f32);
        (
            scale,
            (w - scale * v.width as f32) * 0.5 - scale * v.x as f32,
            (h - scale * v.height as f32) * 0.5 - scale * v.y as f32,
        )
    }

    pub fn hit(&self, size: (f32, f32), pos: Point<Points>) -> Option<usize> {
        let (s, dx, dy) = self.transform(size);
        let (x, y) = (((pos.x.0 - dx) / s) as f64, ((pos.y.0 - dy) / s) as f64);
        self.nodes.iter().rposition(|n| {
            let b = n.bounds;
            x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height
        })
    }

    pub fn node(&self, index: usize) -> Option<&Node> {
        self.nodes.get(index)
    }

    pub fn paint(&self, size: (f32, f32), selected: Option<usize>) -> Painter {
        let (s, x, y) = self.transform(size);
        let mut p = Painter::new().translate(x, y).scale(s, s);
        let v = self.list.viewport();
        if !self.transparent
            && let Some(bg) = v.canvas
        {
            p = p
                .begin_path()
                .rect(bounds(v.view_box))
                .fill_color(color(bg))
                .fill();
        }
        for group in self.list.groups() {
            for item in &group.items {
                p = draw(p.save(), item).restore();
            }
        }
        if let Some(n) = selected.and_then(|i| self.node(i)) {
            p = p
                .stroke_color(Rgba {
                    r: 0.12,
                    g: 0.55,
                    b: 1.,
                    a: 1.,
                })
                .line_width(2.5)
                .stroke_rect(bounds(n.bounds));
        }
        p
    }
}

fn draw(mut p: Painter, item: &DrawItem) -> Painter {
    p = p.begin_path();
    let paint = match item {
        DrawItem::Rect {
            bounds: b,
            radius,
            paint,
        } => {
            p = p.round_rect(bounds(*b), px(*radius as f32));
            paint
        }
        DrawItem::Circle {
            center: [x, y],
            radius,
            paint,
        } => {
            p = p.arc(
                *x as f32,
                *y as f32,
                *radius as f32,
                0.,
                std::f32::consts::TAU,
            );
            paint
        }
        DrawItem::Polygon { points, paint } => {
            for (i, &[x, y]) in points.iter().enumerate() {
                p = if i == 0 {
                    p.move_to(x as f32, y as f32)
                } else {
                    p.line_to(x as f32, y as f32)
                }
            }
            p = p.close_path();
            paint
        }
        DrawItem::Path(path) => {
            for clip in &path.clips {
                p = match clip {
                    DrawLocalClip::Rect { bounds: b, radius } => {
                        p.round_rect(bounds(*b), px(*radius as f32))
                    }
                    DrawLocalClip::TransformedRect {
                        bounds: b,
                        transform: t,
                    } => {
                        let [[a, c], [d, e]] = t.columns;
                        let [x, y] = t.translation;
                        let mut q = p;
                        for (i, (u, v)) in [
                            (b.x, b.y),
                            (b.x + b.width, b.y),
                            (b.x + b.width, b.y + b.height),
                            (b.x, b.y + b.height),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let (xx, yy) = ((a * u + d * v + x) as f32, (c * u + e * v + y) as f32);
                            q = if i == 0 {
                                q.move_to(xx, yy)
                            } else {
                                q.line_to(xx, yy)
                            };
                        }
                        q.close_path()
                    }
                }
                .clip()
                .begin_path();
            }
            use DrawPathCommand::*;
            for &cmd in &path.commands {
                p = match cmd {
                    MoveTo { end: [x, y] } => p.move_to(x as f32, y as f32),
                    LineTo { end: [x, y] } => p.line_to(x as f32, y as f32),
                    QuadTo {
                        control: [a, b],
                        end: [x, y],
                    } => p.quadratic_curve_to(
                        point(px(a as f32), px(b as f32)),
                        point(px(x as f32), px(y as f32)),
                    ),
                    CubicTo {
                        control1: [a, b],
                        control2: [c, d],
                        end: [x, y],
                    } => p.bezier_curve_to(
                        point(px(a as f32), px(b as f32)),
                        point(px(c as f32), px(d as f32)),
                        point(px(x as f32), px(y as f32)),
                    ),
                    Close => p.close_path(),
                    ArcTo { .. } => unreachable!(),
                };
            }
            &path.paint
        }
        DrawItem::Text(t) => {
            let align = match t.anchor {
                DrawTextAnchor::Middle => CanvasTextAlign::Center,
                DrawTextAnchor::Start => CanvasTextAlign::Left,
                DrawTextAnchor::End => CanvasTextAlign::Right,
            };
            let baseline = match t.baseline {
                DrawTextBaseline::Alphabetic => CanvasTextBaseline::Alphabetic,
                _ => CanvasTextBaseline::Middle,
            };
            let family = t
                .style
                .families
                .iter()
                .find_map(|f| match f {
                    DrawFontFamily::Named(name) => Some(name.as_str()),
                    _ => None,
                })
                .unwrap_or("sans-serif");
            let font = format!(
                "{}{} {}px {}",
                if t.style.style == DrawFontStyle::Normal {
                    ""
                } else {
                    "italic "
                },
                t.style.weight.unwrap_or(400),
                t.style.size,
                family
            );
            return p
                .font(&font)
                .text_align(align)
                .text_baseline(baseline)
                .fill_color(color(t.style.fill))
                .fill_text(&t.text, t.position[0] as f32, (t.position[1] + t.dy) as f32);
        }
        _ => unreachable!(),
    };
    if let Some(fill) = paint.fill {
        p = p.fill_color(color(fill)).fill();
    }
    if let Some(s) = &paint.stroke {
        if let Some([a, b]) = s.dash {
            p = p.line_dash(&[px(a as f32), px(b as f32)]);
        }
        p = p
            .line_cap(match s.line_cap {
                DrawLineCap::Butt => LineCap::Butt,
                DrawLineCap::Round => LineCap::Round,
                DrawLineCap::Square => LineCap::Square,
            })
            .line_join(match s.line_join {
                DrawLineJoin::Miter => LineJoin::Miter,
                DrawLineJoin::Round => LineJoin::Round,
                DrawLineJoin::Bevel => LineJoin::Bevel,
            })
            .stroke_color(color(s.color))
            .line_width(s.width as f32)
            .stroke();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_geometry_survives_canvas_replay() {
        use nsh_core::canvas::CanvasOp;
        let item = DrawItem::Polygon {
            points: vec![[0., 0.], [10., 0.], [10., 10.]],
            paint: DrawPaint {
                fill: None,
                stroke: Some(DrawStroke {
                    color: DrawColor {
                        red: 0.,
                        green: 0.,
                        blue: 0.,
                        alpha: 1.,
                    },
                    width: 2.,
                    dash: Some([4., 3.]),
                    line_cap: DrawLineCap::Square,
                    line_join: DrawLineJoin::Bevel,
                }),
            },
        };
        let ops = draw(Painter::new(), &item).finish().ops;
        assert!(ops.contains(&CanvasOp::LineCap(LineCap::Square)));
        assert!(ops.contains(&CanvasOp::LineJoin(LineJoin::Bevel)));
    }

    #[test]
    fn svg_only_overrides_keep_the_original_layout_on_fallback() {
        let source = "flowchart LR\n A --> B & C --> D";
        for mut opts in [
            crate::RenderOptions::default().padding(42.),
            crate::RenderOptions::default().stroke_width(3.),
        ] {
            let svg = crate::render_mermaid(source, &opts).unwrap();
            opts.native_canvas = true;
            let fallback = crate::render_mermaid(source, &opts).unwrap();
            assert!(fallback.scene.is_none());
            assert_eq!(svg.svg(), fallback.svg());
        }
    }
    #[test]
    fn scaled_hit_and_highlight() {
        let opts = crate::RenderOptions {
            native_canvas: true,
            ..Default::default()
        };
        let d = crate::render_mermaid("flowchart LR\n A[Hello] --> B[World]", &opts).unwrap();
        let scene = d.scene.unwrap();
        let size = (600., 200.);
        let (s, x, y) = scene.transform(size);
        let b = scene.node(1).unwrap().bounds;
        let hit = scene.hit(
            size,
            point(
                px(x + (b.x + b.width * 0.5) as f32 * s),
                px(y + (b.y + b.height * 0.5) as f32 * s),
            ),
        );
        assert_eq!(hit, Some(1));
        assert_eq!(scene.node(1).unwrap().label, "World");
        assert_eq!(scene.hit(size, point(px(0.), px(0.))), None);
        assert_ne!(
            scene.paint(size, None).finish(),
            scene.paint(size, hit).finish()
        );
    }
}
