//! Low-level access to the layout algorithms themselves. For a higher-level API, see the [`GummyTree`](crate::GummyTree) struct.
//!
//! ### Layout functions
//!
//! The layout functions all take an [`&mut impl LayoutPartialTree`](crate::LayoutPartialTree) parameter, which represents a single container node and it's direct children.
//!
//! | Function                          | Purpose                                                                                                                                                                                            |
//! | ---                               | ---                                                                                                                                                                                                |
//! | [`compute_flexbox_layout`]        | Layout a Flexbox container and it's direct children                                                                                                                                                |
//! | [`compute_grid_layout`]           | Layout a CSS Grid container and it's direct children                                                                                                                                               |
//! | [`compute_block_layout`]          | Layout a Block container and it's direct children                                                                                                                                                  |
//! | [`compute_leaf_layout`]           | Applies common properties like padding/border/aspect-ratio to a node before deferring to a passed closure to determine it's size. Can be applied to nodes like text or image nodes.                |
//! | [`compute_root_layout`]           | Layout the root node of a tree (regardless of it's layout mode). This function is typically called once to begin a layout run.                                                                     |                                                                      |
//! | [`compute_hidden_layout`]         | Mark a node as hidden during layout (like `Display::None`)                                                                                                                                         |
//! | [`compute_cached_layout`]         | Attempts to find a cached layout for the specified node and layout inputs. Uses the provided closure to compute the layout (and then stores the result in the cache) if no cached layout is found. |
//!
//! ### Other functions
//!
//! | Function                          | Requires                                                                                                                                                                                           | Purpose                                                              |
//! | ---                               | ---                                                                                                                                                                                                | ---                                                                  |
//! | [`round_layout`]                  | [`RoundTree`]                                                                                                                                                                                      | Round a tree of float-valued layouts to integer pixels               |
//! | [`print_tree`](crate::print_tree) | [`PrintTree`](crate::PrintTree)                                                                                                                                                                    | Print a debug representation of a node tree and it's computed layout |
//!
pub(crate) mod common;
pub(crate) mod leaf;

#[cfg(feature = "block_layout")]
pub(crate) mod block;

#[cfg(feature = "float_layout")]
pub(crate) mod float;

#[cfg(feature = "flexbox")]
pub(crate) mod flexbox;

#[cfg(feature = "grid")]
pub(crate) mod grid;

pub use leaf::compute_leaf_layout;

#[cfg(feature = "block_layout")]
pub use self::block::{compute_block_layout, BlockContext, BlockFormattingContext};

#[cfg(feature = "flexbox")]
pub use self::flexbox::compute_flexbox_layout;

#[cfg(feature = "grid")]
pub use self::grid::compute_grid_layout;

#[cfg(feature = "float_layout")]
pub use self::float::{BfcSlot, ContentSlot, FloatContext, FloatIntrinsicWidthCalculator};

use crate::geometry::{Line, Point, Size};
use crate::style::{AvailableSpace, CoreStyle, Overflow};
use crate::tree::{
    Layout, LayoutInput, LayoutOutput, LayoutPartialTree, LayoutPartialTreeExt, NodeId, RoundTree, SizingMode,
};
use crate::util::debug::{debug_log, debug_log_node, debug_pop_node, debug_push_node};
use crate::util::sys::round;
use crate::util::ResolveOrZero;
use crate::{CacheTree, MaybeMath, MaybeResolve};

/// Compute layout for the root node in the tree
pub fn compute_root_layout(tree: &mut impl LayoutPartialTree, root: NodeId, available_space: Size<AvailableSpace>) {
    let parent_size = available_space.into_options();
    let style = tree.get_core_container_style(root);
    let padding = style.padding().resolve_or_zero(parent_size.width, |v, b| tree.calc(v, b));
    let border = style.border().resolve_or_zero(parent_size.width, |v, b| tree.calc(v, b));
    let margin = style.margin().resolve_or_zero(parent_size.width, |v, b| tree.calc(v, b));
    let scrollbar_size = Size {
        width: if style.overflow().y == Overflow::Scroll { style.scrollbar_width() } else { 0.0 },
        height: if style.overflow().x == Overflow::Scroll { style.scrollbar_width() } else { 0.0 },
    };
    let is_rtl = style.direction().is_rtl();
    let is_block = cfg!(feature = "block_layout") && style.is_block();
    let preferred = style.size();
    let minimum = style.min_size();
    let maximum = style.max_size();
    let intrinsic = |size: Size<crate::Dimension>| size.width.is_content_sized() | size.height.is_content_sized();
    let has_intrinsic = intrinsic(preferred) | intrinsic(minimum) | intrinsic(maximum);
    let mut known_dimensions = Size::NONE;
    if is_block || (has_intrinsic && tree.child_count(root) == 0) {
        let ratio = style.aspect_ratio();
        let padding_border = (padding + border).sum_axes();
        let content_box = style.box_sizing() == crate::BoxSizing::ContentBox;
        let stretch = if is_block { parent_size.width.maybe_sub(margin.horizontal_axis_sum()) } else { None };
        drop(style);
        if !has_intrinsic && ratio.is_none() {
            // Without a ratio or intrinsic keywords the axes resolve independently.
            let resolve_axis = |axis: crate::AbsoluteAxis, stretch: Option<f32>| {
                let basis = parent_size.get_abs(axis);
                let floor = padding_border.get_abs(axis);
                let adjustment = if content_box { floor } else { 0.0 };
                let preferred = preferred.get_abs(axis);
                let min = minimum.get_abs(axis);
                let max = maximum.get_abs(axis);
                if preferred.is_auto() && (min.is_auto() || max.is_auto()) {
                    return stretch.maybe_max(floor);
                }
                let resolve =
                    |d: crate::Dimension| d.maybe_resolve(basis, |v, b| tree.calc(v, b)).maybe_add(adjustment);
                let min = resolve(min);
                let max = resolve(max);
                let used = match (min, max) {
                    (Some(min), Some(max)) if max <= min => Some(min),
                    _ => resolve(preferred).maybe_clamp(min, max).or(stretch),
                };
                used.maybe_max(floor)
            };
            known_dimensions = Size {
                width: resolve_axis(crate::AbsoluteAxis::Horizontal, stretch),
                height: resolve_axis(crate::AbsoluteAxis::Vertical, None),
            };
        } else {
            known_dimensions = coupled_root_dimensions(
                tree,
                root,
                available_space,
                [preferred, minimum, maximum],
                ratio,
                content_box,
                stretch,
                padding_border,
                has_intrinsic,
            );
        }
    } else {
        drop(style);
    }

    let output = tree.perform_child_layout(
        root,
        known_dimensions,
        parent_size,
        available_space,
        SizingMode::InherentSize,
        Line::FALSE,
    );
    let location = Point {
        x: if is_rtl { parent_size.width.map_or(0.0, |width| width - output.size.width) } else { 0.0 },
        y: 0.0,
    };

    tree.set_unrounded_layout(
        root,
        &Layout {
            order: 0,
            location,
            size: output.size,
            #[cfg(feature = "content_size")]
            content_size: output.content_size,
            scrollbar_size,
            padding,
            border,
            // TODO: support auto margins for root node?
            margin,
        },
    );
}

/// Resolve a block root's definite style sizes, then stretch an auto width into the viewport.
#[inline]
fn root_dimensions(
    size: Size<Option<f32>>,
    min: Size<Option<f32>>,
    max: Size<Option<f32>>,
    stretch: Option<f32>,
) -> Size<Option<f32>> {
    let constrained = min.zip_map(max, |min, max| match (min, max) {
        (Some(min), Some(max)) if max <= min => Some(min),
        _ => None,
    });
    constrained.or(size.maybe_clamp(min, max)).or(Size { width: stretch, height: None })
}

/// Resolve sizing axes coupled by an aspect ratio or by an intrinsic content measurement.
#[allow(clippy::too_many_arguments)]
fn coupled_root_dimensions(
    tree: &mut impl LayoutPartialTree,
    root: NodeId,
    available: Size<AvailableSpace>,
    styles: [Size<crate::Dimension>; 3],
    ratio: Option<f32>,
    content_box: bool,
    stretch: Option<f32>,
    padding_border: Size<f32>,
    has_intrinsic: bool,
) -> Size<Option<f32>> {
    use crate::AbsoluteAxis::{Horizontal, Vertical};
    let parent = available.into_options();
    let adjustment = if content_box { padding_border } else { Size::ZERO };
    let [mut size, mut min, mut max] = styles.map(|dimension| {
        dimension.maybe_resolve(parent, |v, b| tree.calc(v, b)).maybe_apply_aspect_ratio(ratio).maybe_add(adjustment)
    });
    if !has_intrinsic {
        return root_dimensions(size, min, max, stretch).maybe_max(padding_border);
    }

    let [preferred, minimum, maximum] = styles;
    let stretch = stretch.filter(|_| !preferred.width.is_content_sized());
    let cross = Size { width: stretch.filter(|_| preferred.width.is_auto() && size.width.is_none()), height: None }
        .maybe_clamp(min, max);
    let leaf = tree.child_count(root) == 0;
    if leaf {
        common::resolve_shrink_to_fit_intrinsic_sizes(
            tree,
            root,
            parent,
            available,
            cross,
            [&mut size, &mut min, &mut max],
        );
    } else {
        common::resolve_child_intrinsic_sizes(
            tree,
            root,
            parent,
            available,
            cross,
            [&mut size, &mut min, &mut max],
            Some(Vertical),
        );
    }

    let mut known = root_dimensions(size, min, max, stretch).maybe_clamp(min, max).maybe_max(padding_border);
    if !leaf {
        // A block container resolves its height after laying out its children.
        known.height = None;
        return known;
    }

    for axis in [Horizontal, Vertical] {
        if known.get_abs(axis).is_none() && [minimum, maximum].iter().any(|s| s.get_abs(axis).is_content_sized()) {
            let measured =
                tree.measure_child_size(root, known, parent, available, SizingMode::ContentSize, axis, Line::FALSE);
            let clamped = measured.maybe_clamp(min.get_abs(axis), max.get_abs(axis));
            known = known.with_abs(axis, Some(clamped.max(padding_border.get_abs(axis))));
        }
    }
    known
}

/// Attempts to find a cached layout for the specified node and layout inputs.
///
/// Uses the provided closure to compute the layout (and then stores the result in the cache) if no cached layout is found.
#[inline(always)]
pub fn compute_cached_layout<Tree: CacheTree + ?Sized, ComputeFunction>(
    tree: &mut Tree,
    node: NodeId,
    inputs: LayoutInput,
    compute_uncached: ComputeFunction,
) -> LayoutOutput
where
    ComputeFunction: FnOnce(&mut Tree, NodeId, LayoutInput) -> LayoutOutput,
{
    debug_push_node!(node);

    // First we check if we have a cached result for the given input
    let cache_entry = tree.cache_get(node, &inputs);
    if let Some(cached_size_and_baselines) = cache_entry {
        debug_log_node!(inputs);
        debug_log!("RESULT (CACHED)", dbg:cached_size_and_baselines.size);
        debug_pop_node!();
        return cached_size_and_baselines;
    }

    debug_log_node!(inputs);

    let computed_size_and_baselines = compute_uncached(tree, node, inputs);

    // Cache result
    tree.cache_store(node, &inputs, computed_size_and_baselines);

    debug_log!("RESULT", dbg:computed_size_and_baselines.size);
    debug_pop_node!();

    computed_size_and_baselines
}

/// Rounds the calculated layout to exact pixel values
///
/// In order to ensure that no gaps in the layout are introduced we:
///   - Always round based on the cumulative x/y coordinates (relative to the viewport) rather than
///     parent-relative coordinates
///   - Compute width/height by first rounding the top/bottom/left/right and then computing the difference
///     rather than rounding the width/height directly
///
/// See <https://github.com/facebook/yoga/commit/aa5b296ac78f7a22e1aeaf4891243c6bb76488e2> for more context
///
/// In order to prevent innacuracies caused by rounding already-rounded values, we read from `unrounded_layout`
/// and write to `final_layout`.
pub fn round_layout(tree: &mut impl RoundTree, node_id: NodeId) {
    return round_layout_inner(tree, node_id, 0.0, 0.0);

    /// Recursive function to apply rounding to all descendents
    fn round_layout_inner(tree: &mut impl RoundTree, node_id: NodeId, cumulative_x: f32, cumulative_y: f32) {
        let unrounded_layout = tree.get_unrounded_layout(node_id);
        let mut layout = unrounded_layout;

        let cumulative_x = cumulative_x + unrounded_layout.location.x;
        let cumulative_y = cumulative_y + unrounded_layout.location.y;

        layout.location.x = round(unrounded_layout.location.x);
        layout.location.y = round(unrounded_layout.location.y);
        layout.size.width = round(cumulative_x + unrounded_layout.size.width) - round(cumulative_x);
        layout.size.height = round(cumulative_y + unrounded_layout.size.height) - round(cumulative_y);
        layout.scrollbar_size.width = round(unrounded_layout.scrollbar_size.width);
        layout.scrollbar_size.height = round(unrounded_layout.scrollbar_size.height);
        layout.border.left = round(cumulative_x + unrounded_layout.border.left) - round(cumulative_x);
        layout.border.right = round(cumulative_x + unrounded_layout.size.width)
            - round(cumulative_x + unrounded_layout.size.width - unrounded_layout.border.right);
        layout.border.top = round(cumulative_y + unrounded_layout.border.top) - round(cumulative_y);
        layout.border.bottom = round(cumulative_y + unrounded_layout.size.height)
            - round(cumulative_y + unrounded_layout.size.height - unrounded_layout.border.bottom);
        layout.padding.left = round(cumulative_x + unrounded_layout.padding.left) - round(cumulative_x);
        layout.padding.right = round(cumulative_x + unrounded_layout.size.width)
            - round(cumulative_x + unrounded_layout.size.width - unrounded_layout.padding.right);
        layout.padding.top = round(cumulative_y + unrounded_layout.padding.top) - round(cumulative_y);
        layout.padding.bottom = round(cumulative_y + unrounded_layout.size.height)
            - round(cumulative_y + unrounded_layout.size.height - unrounded_layout.padding.bottom);

        #[cfg(feature = "content_size")]
        round_content_size(&mut layout, unrounded_layout.content_size, cumulative_x, cumulative_y);

        tree.set_final_layout(node_id, &layout);

        let child_count = tree.child_count(node_id);
        for index in 0..child_count {
            let child = tree.get_child_id(node_id, index);
            round_layout_inner(tree, child, cumulative_x, cumulative_y);
        }
    }

    #[cfg(feature = "content_size")]
    #[inline(always)]
    /// Round content size variables.
    /// This is split into a separate function to make it easier to feature flag.
    fn round_content_size(
        layout: &mut Layout,
        unrounded_content_size: Size<f32>,
        cumulative_x: f32,
        cumulative_y: f32,
    ) {
        layout.content_size.width = round(cumulative_x + unrounded_content_size.width) - round(cumulative_x);
        layout.content_size.height = round(cumulative_y + unrounded_content_size.height) - round(cumulative_y);
    }
}

/// Creates a layout for this node and its children, recursively.
/// Each hidden node has zero size and is placed at the origin
pub fn compute_hidden_layout(tree: &mut (impl LayoutPartialTree + CacheTree), node: NodeId) -> LayoutOutput {
    // Clear cache and set zeroed-out layout for the node
    tree.cache_clear(node);
    tree.set_unrounded_layout(node, &Layout::with_order(0));

    // Perform hidden layout on all children
    for index in 0..tree.child_count(node) {
        let child_id = tree.get_child_id(node, index);
        tree.compute_child_layout(child_id, LayoutInput::HIDDEN);
    }

    LayoutOutput::HIDDEN
}

/// A module for unified re-exports of detailed layout info structs, used by low level API
#[cfg(feature = "detailed_layout_info")]
pub mod detailed_info {
    #[cfg(feature = "grid")]
    pub use super::grid::{DetailedGridInfo, DetailedGridItemsInfo, DetailedGridTracksInfo};
}

#[cfg(test)]
mod tests {
    use super::compute_hidden_layout;
    use crate::geometry::{Point, Size};
    use crate::style::{Display, Style};
    use crate::GummyTree;

    #[test]
    fn hidden_layout_should_hide_recursively() {
        let mut gummy: GummyTree<()> = GummyTree::new();

        let style: Style = Style { display: Display::Flex, size: Size::from_lengths(50.0, 50.0), ..Default::default() };

        let grandchild_00 = gummy.new_leaf(style.clone()).unwrap();
        let grandchild_01 = gummy.new_leaf(style.clone()).unwrap();
        let child_00 = gummy.new_with_children(style.clone(), &[grandchild_00, grandchild_01]).unwrap();

        let grandchild_02 = gummy.new_leaf(style.clone()).unwrap();
        let child_01 = gummy.new_with_children(style.clone(), &[grandchild_02]).unwrap();

        let root = gummy
            .new_with_children(
                Style { display: Display::None, size: Size::from_lengths(50.0, 50.0), ..Default::default() },
                &[child_00, child_01],
            )
            .unwrap();

        compute_hidden_layout(&mut gummy.as_layout_tree(), root);

        // Whatever size and display-mode the nodes had previously,
        // all layouts should resolve to ZERO due to the root's DISPLAY::NONE

        for node in [root, child_00, child_01, grandchild_00, grandchild_01, grandchild_02] {
            let layout = gummy.layout(node).unwrap();
            assert_eq!(layout.size, Size::zero());
            assert_eq!(layout.location, Point::zero());
        }
    }
}
