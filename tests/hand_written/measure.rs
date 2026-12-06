#[cfg(test)]
mod measure {
    use gummy::prelude::*;
    use gummy_test_helpers::{new_test_tree, test_measure_function, TestNodeContext};

    const HUNDRED_HUNDRED: TestNodeContext = TestNodeContext::fixed(100.0, 100.0);
    const HUNDRED_FIFTY: TestNodeContext = TestNodeContext::fixed(100.0, 50.0);
    const FIFTY_FIFTY: TestNodeContext = TestNodeContext::fixed(50.0, 50.0);

    #[test]
    fn intrinsic_keyword_widths() {
        use AvailableSpace::{Definite, MaxContent, MinContent};

        // The text is 30–50px wide. Add 6px padding to get the intrinsic border-box widths.
        let min = Dimension::min_content();
        let max = Dimension::max_content();
        let fit = Dimension::fit_content();
        for (keyword, available, expected) in [
            (min, Definite(200.0), 36.0),
            (max, Definite(200.0), 56.0),
            (fit, Definite(20.0), 36.0),
            (fit, Definite(44.0), 40.0),
            (fit, Definite(200.0), 56.0),
            (fit, MinContent, 36.0),
            (fit, MaxContent, 56.0),
        ] {
            let parent_width = match available {
                Definite(px) => Dimension::length(px),
                MinContent => min,
                MaxContent => max,
            };
            let space = Size { width: available, height: MaxContent };
            for (width, min_width, max_width, expected) in [
                (keyword, auto(), auto(), expected),
                (length(10.0_f32), keyword, auto(), expected),
                (length(100.0_f32), auto(), keyword, expected),
                (keyword, auto(), length(20.0_f32), 20.0),
                (length(10.0_f32), keyword, length(20.0_f32), expected),
            ] {
                for display in [None, Some(Display::Block), Some(Display::Flex)] {
                    for parent in [None, Some(Display::Block), Some(Display::Flex)] {
                        let mut tree = new_test_tree();
                        let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
                        let style = Style {
                            display: display.unwrap_or(Display::Block),
                            size: Size { width, height: auto() },
                            min_size: Size { width: min_width, height: auto() },
                            max_size: Size { width: max_width, height: auto() },
                            flex_shrink: 0.0,
                            padding: Rect { left: length(3.0_f32), right: length(3.0_f32), ..zero() },
                            margin: Rect { left: length(2.0_f32), right: length(2.0_f32), ..zero() },
                            ..Style::default()
                        };
                        let subject = if display.is_some() {
                            let leaf = tree.new_leaf_with_context(Style::default(), text).unwrap();
                            tree.new_with_children(style, &[leaf])
                        } else {
                            tree.new_leaf_with_context(style, text)
                        }
                        .unwrap();
                        let root = match parent {
                            Some(display) => {
                                let size = Size { width: parent_width, height: auto() };
                                tree.new_with_children(Style { display, size, ..Style::default() }, &[subject]).unwrap()
                            }
                            None => subject,
                        };
                        tree.compute_layout_with_measure(root, space, test_measure_function).unwrap();
                        assert_eq!(
                            tree.layout(subject).unwrap().size.width,
                            expected,
                            "{display:?} in {parent:?} at {available:?}, width {width:?}, min {min_width:?}, max {max_width:?}"
                        );
                        if parent.is_some() && !available.is_definite() {
                            // The parent sizes to the child's contribution, including its two 2px margins.
                            assert_eq!(
                                tree.layout(root).unwrap().size.width,
                                expected + 4.0,
                                "{parent:?} at {available:?}, child width {width:?}, min {min_width:?}, max {max_width:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn intrinsic_keyword_heights_use_wrapped_content() {
        for keyword in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
            for (height, min_height, max_height) in
                [(keyword, auto(), auto()), (length(5.0_f32), keyword, auto()), (length(90.0_f32), auto(), keyword)]
            {
                for display in [None, Some(Display::Block), Some(Display::Flex)] {
                    for (parent, flex_direction, width) in [
                        (Display::Block, FlexDirection::Row, auto()),
                        (Display::Flex, FlexDirection::Column, auto()),
                        (Display::Flex, FlexDirection::Row, auto()),
                        (Display::Flex, FlexDirection::Row, length(30.0_f32)),
                    ] {
                        let mut tree = new_test_tree();
                        let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
                        let style = Style {
                            display: display.unwrap_or(Display::Block),
                            align_items: AlignItems::Start,
                            size: Size { width, height },
                            min_size: Size { width: auto(), height: min_height },
                            max_size: Size { width: auto(), height: max_height },
                            ..Style::default()
                        };
                        let subject = if display.is_some() {
                            let leaf = tree.new_leaf_with_context(Style::default(), text).unwrap();
                            tree.new_with_children(style, &[leaf])
                        } else {
                            tree.new_leaf_with_context(style, text)
                        }
                        .unwrap();
                        let parent_style = Style {
                            display: parent,
                            flex_direction,
                            size: Size { width: length(30.0_f32), height: length(100.0_f32) },
                            ..Style::default()
                        };
                        let root = tree.new_with_children(parent_style, &[subject]).unwrap();
                        tree.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
                        assert_eq!(
                            tree.layout(subject).unwrap().size,
                            Size { width: 30.0, height: 20.0 },
                            "{display:?} in {parent:?} ({flex_direction:?}), height {height:?}, min {min_height:?}, max {max_height:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn intrinsic_keyword_flex_basis_overrides_width() {
        for (basis, parent_width, expected) in [
            (Dimension::min_content(), 200.0, 36.0),
            (Dimension::max_content(), 200.0, 56.0),
            (Dimension::fit_content(), 20.0, 36.0),
            (Dimension::fit_content(), 44.0, 40.0),
            (Dimension::fit_content(), 200.0, 56.0),
        ] {
            let mut tree = new_test_tree();
            let style = Style {
                flex_basis: basis,
                flex_shrink: 0.0,
                size: Size { width: length(100.0_f32), height: auto() },
                min_size: Size { width: length(0.0_f32), height: auto() },
                padding: Rect { left: length(3.0_f32), right: length(3.0_f32), ..zero() },
                margin: Rect { left: length(2.0_f32), right: length(2.0_f32), ..zero() },
                ..Style::default()
            };
            let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
            let item = tree.new_leaf_with_context(style, text).unwrap();
            let size = Size { width: Dimension::length(parent_width), height: auto() };
            let flex =
                tree.new_with_children(Style { display: Display::Flex, size, ..Style::default() }, &[item]).unwrap();
            tree.compute_layout_with_measure(flex, Size::MAX_CONTENT, test_measure_function).unwrap();
            assert_eq!(tree.layout(item).unwrap().size.width, expected, "basis {basis:?} in {parent_width}px");
        }
    }

    #[test]
    fn fit_content_flex_basis_with_percentage_padding_and_ratio() {
        let mut tree = new_test_tree();
        let style = Style {
            flex_basis: Dimension::fit_content(),
            size: Size { width: Dimension::length(150.0), height: auto() },
            padding: Rect { left: percent(0.1_f32), right: percent(0.1_f32), ..zero() },
            aspect_ratio: Some(2.0),
            ..Style::default()
        };
        let text = TestNodeContext::ahem_text("HH\u{200b}HHH".into(), Default::default());
        let item = tree.new_leaf_with_context(style, text).unwrap();
        let flex = Style {
            display: Display::Flex,
            align_items: AlignItems::Start,
            size: Size { width: Dimension::length(200.0), height: auto() },
            ..Style::default()
        };
        let root = tree.new_with_children(flex, &[item]).unwrap();
        tree.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
        assert_eq!(tree.layout(item).unwrap().size, Size { width: 90.0, height: 45.0 });
    }

    #[test]
    fn intrinsic_keyword_flex_basis_ignores_max_width_before_shrinking() {
        for display in [Display::Block, Display::Flex] {
            for basis in [Dimension::max_content(), Dimension::fit_content()] {
                let mut tree = new_test_tree();
                let wide = Size { width: Dimension::length(100.0), height: Dimension::length(10.0) };
                let content = tree.new_leaf(Style { size: wide, flex_shrink: 0.0, ..Style::default() }).unwrap();
                let item_style = Style {
                    display,
                    flex_basis: basis,
                    min_size: zero(),
                    max_size: Size { width: length(60.0_f32), height: auto() },
                    ..Style::default()
                };
                let item = tree.new_with_children(item_style, &[content]).unwrap();
                let sibling = tree.new_leaf(Style { size: wide, min_size: zero(), ..Style::default() }).unwrap();
                let size = Size { width: length(80.0_f32), height: auto() };
                let root = tree
                    .new_with_children(Style { display: Display::Flex, size, ..Style::default() }, &[item, sibling])
                    .unwrap();
                tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
                // Both items shrink equally from a 100px base.
                assert_eq!(tree.layout(item).unwrap().size.width, 40.0);
                assert_eq!(tree.layout(sibling).unwrap().size.width, 40.0);
            }
        }
    }

    #[test]
    fn intrinsic_keywords_with_aspect_ratio() {
        let overflow = Some(Size { width: Dimension::length(150.0), height: Dimension::length(90.0) });
        for display in [Display::Block, Display::Flex] {
            for keyword in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
                for (parent, child, min_size, width, height) in [
                    (Display::Block, None, auto(), 80.0, 40.0),
                    (Display::Flex, None, auto(), 80.0, 40.0),
                    (Display::Block, overflow, zero(), 80.0, 40.0),
                    (Display::Flex, overflow, zero(), 80.0, 40.0),
                    (Display::Block, overflow, auto(), 150.0, 90.0),
                    (Display::Flex, overflow, auto(), 80.0, 90.0),
                ] {
                    for (size, expected) in [
                        (Size { width: keyword, height: Dimension::length(40.0) }, Size { width, height: 40.0 }),
                        (Size { width: Dimension::length(80.0), height: keyword }, Size { width: 80.0, height }),
                    ] {
                        let mut tree = new_test_tree();
                        let style = Style {
                            display,
                            size,
                            min_size,
                            aspect_ratio: Some(2.0),
                            flex_shrink: 0.0,
                            ..Style::default()
                        };
                        let subject = if let Some(size) = child {
                            let leaf = tree.new_leaf(Style { size, ..Style::default() }).unwrap();
                            tree.new_with_children(style, &[leaf]).unwrap()
                        } else {
                            tree.new_leaf(style).unwrap()
                        };
                        let root_style = Style {
                            display: parent,
                            size: Size { width: length(400.0_f32), height: length(400.0_f32) },
                            align_items: AlignItems::Start,
                            ..Style::default()
                        };
                        let root = tree.new_with_children(root_style, &[subject]).unwrap();
                        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
                        assert_eq!(
                            tree.layout(subject).unwrap().size,
                            expected,
                            "{parent:?}/{display:?}, {size:?}, minimum {min_size:?}, contents {child:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn measure_root() {
        let mut gummy = new_test_tree();
        let node = gummy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();
        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(node).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(node).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child() {
        let mut gummy = new_test_tree();

        let child = gummy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = gummy.new_with_children(Style::default(), &[child]).unwrap();
        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(node).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(node).unwrap().size.height, 100.0);

        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_constraint() {
        let mut gummy = new_test_tree();
        let child = gummy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = gummy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(50.0), height: auto() }, ..Default::default() },
                &[child],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        // Parent
        assert_eq!(gummy.layout(node).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(node).unwrap().size.height, 100.0);
        // Child
        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_constraint_padding_parent() {
        let mut gummy = new_test_tree();
        let child = gummy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(50.0), height: auto() },
                    padding: Rect {
                        left: LengthPercentage::from_length(10.0),
                        right: LengthPercentage::from_length(10.0),
                        top: LengthPercentage::from_length(10.0),
                        bottom: LengthPercentage::from_length(10.0),
                    },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(node).unwrap().location.x, 0.0);
        assert_eq!(gummy.layout(node).unwrap().location.y, 0.0);
        assert_eq!(gummy.layout(node).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(node).unwrap().size.height, 120.0);

        assert_eq!(gummy.layout(child).unwrap().location.x, 10.0);
        assert_eq!(gummy.layout(child).unwrap().location.y, 10.0);
        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_with_flex_grow() {
        let mut gummy = new_test_tree();
        let child0 = gummy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                ..Default::default()
            })
            .unwrap();

        let child1 = gummy.new_leaf_with_context(Style { flex_grow: 1.0, ..Default::default() }, FIFTY_FIFTY).unwrap();

        let node = gummy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(100.0), height: auto() }, ..Default::default() },
                &[child0, child1],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child1).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(child1).unwrap().size.height, 50.0);
    }

    #[test]
    fn measure_child_with_flex_shrink() {
        let mut gummy = new_test_tree();
        let child0 = gummy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .unwrap();

        let child1 = gummy.new_leaf_with_context(Style::default(), HUNDRED_FIFTY).unwrap();

        let node = gummy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(100.0), height: auto() }, ..Default::default() },
                &[child0, child1],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child1).unwrap().size.height, 50.0);
    }

    #[test]
    fn remeasure_child_after_growing() {
        let mut gummy = new_test_tree();
        let child0 = gummy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                ..Default::default()
            })
            .unwrap();

        let child1 = gummy
            .new_leaf_with_context(
                Style { flex_grow: 1.0, ..Default::default() },
                TestNodeContext::aspect_ratio(10.0, 2.0),
            )
            .unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: auto() },
                    align_items: AlignItems::START,
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child1).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(child1).unwrap().size.height, 100.0);
    }

    #[test]
    fn remeasure_child_after_shrinking() {
        let mut gummy = new_test_tree();

        let child0 = gummy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .unwrap();

        let child1 = gummy.new_leaf_with_context(Style::default(), TestNodeContext::aspect_ratio(100.0, 2.0)).unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: auto() },
                    align_items: AlignItems::START,
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child1).unwrap().size.height, 200.0);
    }

    #[test]
    fn remeasure_child_after_stretching() {
        let mut gummy: GummyTree<()> = GummyTree::new();

        fn custom_measure_function(
            known_dimensions: Size<Option<f32>>,
            _available_space: Size<AvailableSpace>,
            _node_id: NodeId,
            _node_context: Option<&mut ()>,
            _style: &Style,
        ) -> gummy::geometry::Size<f32> {
            let height = known_dimensions.height.unwrap_or(50.0);
            let width = known_dimensions.width.unwrap_or(height);
            Size { width, height }
        }

        let child = gummy.new_leaf_with_context(Style::default(), ()).unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, custom_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn width_overrides_measure() {
        let mut gummy = new_test_tree();
        let child = gummy
            .new_leaf_with_context(
                Style { size: Size { width: Dimension::from_length(50.0), height: auto() }, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = gummy.new_with_children(Style::default(), &[child]).unwrap();
        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn height_overrides_measure() {
        let mut gummy = new_test_tree();
        let child = gummy
            .new_leaf_with_context(
                Style { size: Size { width: auto(), height: Dimension::from_length(50.0) }, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = gummy.new_with_children(Style::default(), &[child]).unwrap();
        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 50.0);
    }

    #[test]
    fn flex_basis_overrides_measure() {
        let mut gummy = new_test_tree();
        let child0 = gummy
            .new_leaf(Style { flex_basis: Dimension::from_length(50.0), flex_grow: 1.0, ..Default::default() })
            .unwrap();

        let child1 = gummy
            .new_leaf_with_context(
                Style { flex_basis: Dimension::from_length(50.0), flex_grow: 1.0, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(200.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child0).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child0).unwrap().size.height, 100.0);
        assert_eq!(gummy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child1).unwrap().size.height, 100.0);
    }

    #[test]
    fn stretch_overrides_measure() {
        let mut gummy = new_test_tree();
        let child = gummy.new_leaf_with_context(Style::default(), FIFTY_FIFTY).unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_absolute_child() {
        let mut gummy = new_test_tree();
        let child = gummy
            .new_leaf_with_context(Style { position: Position::Absolute, ..Default::default() }, FIFTY_FIFTY)
            .unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 50.0);
    }

    #[test]
    fn ignore_invalid_measure() {
        let mut gummy = new_test_tree();
        let child = gummy.new_leaf(Style { flex_grow: 1.0, ..Default::default() }).unwrap();

        let node = gummy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        gummy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(gummy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(gummy.layout(child).unwrap().size.height, 100.0);
    }
}
