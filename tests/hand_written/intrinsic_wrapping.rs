use gummy::prelude::*;
use gummy_test_helpers::{TestNodeContext, new_test_tree, test_measure_function};

#[test]
fn intrinsic_height_wraps_at_used_shrink_to_fit_width() {
    for parent in [None, Some(Display::Block), Some(Display::Flex)] {
        for keyword in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
            let mut tree = new_test_tree();
            let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
            let style = Style {
                display: Display::Block,
                position: if parent.is_some() { Position::Absolute } else { Position::Relative },
                size: Size { width: auto(), height: keyword },
                max_size: Size { width: length(30.0_f32), height: auto() },
                ..Style::default()
            };
            let subject = tree.new_leaf_with_context(style, text).unwrap();
            let root = match parent {
                Some(display) => tree
                    .new_with_children(
                        Style {
                            display,
                            size: Size { width: length(200.0_f32), height: length(100.0_f32) },
                            ..Style::default()
                        },
                        &[subject],
                    )
                    .unwrap(),
                None => subject,
            };
            tree.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
            assert_eq!(
                tree.layout(subject).unwrap().size,
                Size { width: 30.0, height: 20.0 },
                "{parent:?} {keyword:?}"
            );
        }
    }
}

#[test]
fn measured_root_recomputes_height_at_its_intrinsic_min_width() {
    let mut tree = new_test_tree();
    let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
    let root = tree
        .new_leaf_with_context(
            Style {
                display: Display::Flex,
                size: Size { width: auto(), height: Dimension::min_content() },
                min_size: Size { width: Dimension::max_content(), height: auto() },
                ..Style::default()
            },
            text,
        )
        .unwrap();
    let space = Size { width: AvailableSpace::Definite(30.0), height: AvailableSpace::MaxContent };
    tree.compute_layout_with_measure(root, space, test_measure_function).unwrap();
    assert_eq!(tree.layout(root).unwrap().size, Size { width: 50.0, height: 10.0 });
}

#[test]
fn intrinsic_width_transfers_clamped_size_through_aspect_ratio() {
    for (child_height, max_width, expected) in
        [(1.0_f32, 40.0_f32, Size { width: 40.0, height: 20.0 }), (80.0, 800.0, Size { width: 100.0, height: 80.0 })]
    {
        let mut tree = new_test_tree();
        let leaf = tree
            .new_leaf(Style {
                size: Size { width: length(100.0_f32), height: length(child_height) },
                ..Style::default()
            })
            .unwrap();
        let subject = tree
            .new_with_children(
                Style {
                    display: Display::Block,
                    aspect_ratio: Some(2.0),
                    size: Size { width: Dimension::max_content(), height: auto() },
                    max_size: Size { width: length(max_width), height: length(800.0_f32) },
                    ..Style::default()
                },
                &[leaf],
            )
            .unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Block,
                    size: Size { width: length(300.0_f32), height: auto() },
                    ..Style::default()
                },
                &[subject],
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        assert_eq!(tree.layout(subject).unwrap().size, expected);
    }
}
