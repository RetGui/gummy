use gummy::prelude::*;

#[test]
fn max_content_column_preserves_flex_basis_with_negative_margin() {
    let mut tree = GummyTree::<()>::new();
    let item = tree
        .new_leaf_with_context(
            Style { flex_grow: 1.0, margin: Rect { top: length(-10.0_f32), ..zero() }, ..Style::default() },
            (),
        )
        .unwrap();
    let column = tree
        .new_with_children(
            Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Style::default() },
            &[item],
        )
        .unwrap();
    tree.compute_layout_with_measure(column, Size::MAX_CONTENT, |_, _, _, _, _| Size { width: 15.0, height: 40.0 })
        .unwrap();

    // The negative margin leaves 10px of growable space after the 40px base determines the column height.
    assert_eq!(tree.layout(column).unwrap().size.height, 40.0);
    assert_eq!(tree.layout(item).unwrap().size.height, 50.0);
}

#[test]
fn intrinsic_flex_basis_transfers_only_a_definite_stretched_cross_size() {
    for keyword in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        for (width, basis) in [(auto(), keyword), (keyword, auto())] {
            for (wrap, height, expected) in [
                (FlexWrap::NoWrap, auto(), Size { width: 30.0, height: 30.0 }),
                (FlexWrap::NoWrap, length(300.0_f32), Size { width: 300.0, height: 300.0 }),
                (FlexWrap::Wrap, length(300.0_f32), Size { width: 30.0, height: 300.0 }),
            ] {
                let mut tree = GummyTree::<()>::new();
                let content_size = Size { width: length(30.0_f32), height: length(20.0_f32) };
                let content = tree.new_leaf(Style { size: content_size, ..Style::default() }).unwrap();
                let item_style = Style {
                    display: Display::Block,
                    size: Size { width, height: auto() },
                    flex_basis: basis,
                    aspect_ratio: Some(1.0),
                    ..Style::default()
                };
                let item = tree.new_with_children(item_style, &[content]).unwrap();
                let container = Style {
                    display: Display::Flex,
                    size: Size { width: length(500.0_f32), height },
                    flex_wrap: wrap,
                    ..Style::default()
                };
                let root = tree.new_with_children(container, &[item]).unwrap();
                let viewport = Size { width: AvailableSpace::Definite(500.0), height: AvailableSpace::Definite(300.0) };
                tree.compute_layout(root, viewport).unwrap();
                assert_eq!(tree.layout(item).unwrap().size, expected, "{width:?}, {basis:?}, {wrap:?}, {height:?}");
                assert_eq!(tree.layout(root).unwrap().size.height, expected.height);
            }
        }
    }
}

#[test]
fn intrinsic_main_size_transfers_to_auto_cross_size_after_flexing() {
    for keyword in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        for direction in [FlexDirection::Row, FlexDirection::Column] {
            let mut tree = GummyTree::<()>::new();
            let content_size = Size { width: length(30.0_f32), height: length(20.0_f32) };
            let content = tree.new_leaf(Style { size: content_size, ..Style::default() }).unwrap();
            let item_style = Style {
                display: Display::Block,
                size: match direction {
                    FlexDirection::Row => Size { width: keyword, height: auto() },
                    _ => Size { width: auto(), height: keyword },
                },
                aspect_ratio: Some(1.0),
                flex_grow: 1.0,
                min_size: zero(),
                ..Style::default()
            };
            let item = tree.new_with_children(item_style, &[content]).unwrap();
            let container = Style {
                display: Display::Flex,
                size: Size { width: percent(1.0_f32), height: percent(1.0_f32) },
                flex_direction: direction,
                align_items: AlignItems::START,
                ..Style::default()
            };
            let root = tree.new_with_children(container, &[item]).unwrap();
            for side in [500.0_f32, 10.0] {
                let space = Size { width: AvailableSpace::Definite(side), height: AvailableSpace::Definite(side) };
                tree.compute_layout(root, space).unwrap();
                assert_eq!(
                    tree.layout(item).unwrap().size,
                    Size { width: side, height: side },
                    "{keyword:?}, {direction:?}"
                );
            }
        }
    }
}
