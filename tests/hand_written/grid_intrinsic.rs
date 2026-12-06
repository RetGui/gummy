use gummy::prelude::*;
use gummy_test_helpers::{TestNodeContext, new_test_tree, test_measure_function};

#[test]
fn grid_items_resolve_intrinsic_widths_before_stretch() {
    for (width, min, max, expected) in [
        (Dimension::min_content(), auto(), auto(), 30.0),
        (Dimension::max_content(), auto(), auto(), 50.0),
        (Dimension::fit_content(), auto(), auto(), 50.0),
        (length(10.0_f32), Dimension::max_content(), auto(), 50.0),
        (auto(), auto(), Dimension::min_content(), 30.0),
    ] {
        let mut tree = new_test_tree();
        let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
        let subject = tree
            .new_leaf_with_context(
                Style {
                    size: Size { width, height: Dimension::max_content() },
                    min_size: Size { width: min, height: auto() },
                    max_size: Size { width: max, height: auto() },
                    ..Style::default()
                },
                text,
            )
            .unwrap();
        let grid = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: length(200.0_f32), height: length(100.0_f32) },
                    ..Style::default()
                },
                &[subject],
            )
            .unwrap();
        tree.compute_layout_with_measure(grid, Size::MAX_CONTENT, test_measure_function).unwrap();
        let expected_height = if expected == 30.0 { 20.0 } else { 10.0 };
        assert_eq!(tree.layout(subject).unwrap().size, Size { width: expected, height: expected_height });
    }

    let mut tree = new_test_tree();
    let leaf = tree
        .new_leaf(Style { size: Size { width: length(40.0_f32), height: length(10.0_f32) }, ..Style::default() })
        .unwrap();
    let block = tree
        .new_with_children(
            Style {
                display: Display::Block,
                size: Size { width: Dimension::max_content(), height: auto() },
                ..Style::default()
            },
            &[leaf],
        )
        .unwrap();
    let grid = tree
        .new_with_children(
            Style {
                display: Display::Grid,
                size: Size { width: length(300.0_f32), height: auto() },
                ..Style::default()
            },
            &[block],
        )
        .unwrap();
    tree.compute_layout(grid, Size::MAX_CONTENT).unwrap();
    assert_eq!(tree.layout(block).unwrap().size.width, 40.0);
}

#[test]
fn intrinsic_max_width_wraps_an_unstretched_grid_item() {
    let mut tree = new_test_tree();
    let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
    let item = tree
        .new_leaf_with_context(
            Style {
                justify_self: JustifySelf::Start,
                max_size: Size { width: Dimension::min_content(), height: auto() },
                ..Style::default()
            },
            text,
        )
        .unwrap();
    let grid = tree
        .new_with_children(
            Style {
                display: Display::Grid,
                size: Size { width: length(200.0_f32), height: auto() },
                ..Style::default()
            },
            &[item],
        )
        .unwrap();
    tree.compute_layout_with_measure(grid, Size::MAX_CONTENT, test_measure_function).unwrap();
    assert_eq!(tree.layout(item).unwrap().size, Size { width: 30.0, height: 20.0 });
    assert_eq!(tree.layout(grid).unwrap().size.height, 20.0);
}

#[test]
fn intrinsic_grid_tracks_use_the_items_resolved_contributions() {
    for (grid_width, item_width, expected) in [
        (Dimension::max_content(), Dimension::min_content(), 30.0),
        (Dimension::min_content(), Dimension::max_content(), 50.0),
        (Dimension::min_content(), auto(), 30.0),
        (Dimension::max_content(), auto(), 50.0),
        (Dimension::fit_content(), auto(), 40.0),
    ] {
        let mut tree = new_test_tree();
        let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
        let item = tree
            .new_leaf_with_context(Style { size: Size { width: item_width, height: auto() }, ..Style::default() }, text)
            .unwrap();
        let grid = tree
            .new_with_children(
                Style { display: Display::Grid, size: Size { width: grid_width, height: auto() }, ..Style::default() },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            grid,
            Size { width: AvailableSpace::Definite(40.0), height: AvailableSpace::MaxContent },
            test_measure_function,
        )
        .unwrap();
        assert_eq!(tree.layout(grid).unwrap().size.width, expected, "{grid_width:?} / {item_width:?}");
    }
}
