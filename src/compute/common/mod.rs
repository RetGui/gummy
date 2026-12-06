//! Generic code that is shared between multiple layout algorithms
pub(crate) mod alignment;

#[cfg(feature = "content_size")]
pub(crate) mod content_size;

use crate::BoxSizing;
use crate::geometry::{AbsoluteAxis, Line, Size};
use crate::style::{AvailableSpace, CoreStyle, Dimension};
use crate::tree::{LayoutPartialTree, LayoutPartialTreeExt, NodeId, SizingMode};
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};

/// Fit-content uses the stretch-fit size clamped between the content sizes.
/// Under an intrinsic constraint, only that constraint's measurement is needed.
/// <https://www.w3.org/TR/css-sizing-3/#fit-content-size>
pub(crate) fn measure_content_size(constraint: AvailableSpace, mut measure: impl FnMut(AvailableSpace) -> f32) -> f32 {
    match constraint {
        AvailableSpace::Definite(stretch) => {
            let min = measure(AvailableSpace::MinContent);
            if stretch <= min { min } else { stretch.min(measure(AvailableSpace::MaxContent)).max(min) }
        }
        constraint => measure(constraint),
    }
}

/// Resolve content-based preferred, minimum, and maximum sizes to border-box measurements.
/// Measure width first because wrapping at the resolved width determines the content height.
/// <https://www.w3.org/TR/css-sizing-3/#intrinsic-sizes>
pub(crate) fn resolve_intrinsic_sizes<T: LayoutPartialTree>(
    tree: &mut T,
    node: NodeId,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    [preferred, minimum, maximum]: [Size<Dimension>; 3],
    [size, min_size, max_size]: [&mut Size<Option<f32>>; 3],
    known: Size<Option<f32>>,
    mut measure: impl FnMut(&mut T, AbsoluteAxis, AvailableSpace, Size<Option<f32>>) -> f32,
) {
    if ![preferred, minimum, maximum]
        .iter()
        .any(|value| value.width.is_content_sized() || value.height.is_content_sized())
    {
        return;
    }
    let style = tree.get_core_container_style(node);
    // The stretch-fit margin box fills the available space. Our probes return border boxes.
    let margins = style.margin().resolve_or_zero(parent.width, |v, b| tree.calc(v, b)).sum_axes();
    let stretch = available.maybe_sub(margins);
    let ratio = style.aspect_ratio();
    let adjustment = if ratio.is_some() && style.box_sizing() == BoxSizing::ContentBox {
        (style.padding().resolve_or_zero(parent.width, |v, b| tree.calc(v, b))
            + style.border().resolve_or_zero(parent.width, |v, b| tree.calc(v, b)))
        .sum_axes()
    } else {
        Size::ZERO
    };
    let definite_preferred = if ratio.is_some() {
        style.size().maybe_resolve(parent, |v, b| tree.calc(v, b)).maybe_add(adjustment)
    } else {
        Size::NONE
    };
    let automatic_minimum = style.min_size().zip_map(Size::from(style.overflow()), |minimum, overflow| {
        minimum.is_auto() && !style.replaced() && !overflow.is_scroll_container()
    });
    drop(style);
    let transfer = |border_box: Size<Option<f32>>| {
        border_box.maybe_sub(adjustment).maybe_max(Size::ZERO).maybe_apply_aspect_ratio(ratio).maybe_add(adjustment)
    };
    for axis in [AbsoluteAxis::Horizontal, AbsoluteAxis::Vertical] {
        let cross_size = known.or(*size).maybe_clamp(*min_size, *max_size).with_abs(axis, None);
        // With a definite preferred size in the other axis, intrinsic sizing
        // keywords resolve through the ratio, including those on min/max properties.
        // https://www.w3.org/TR/css-sizing-4/#aspect-ratio-automatic
        let cross_preferred = definite_preferred.with_abs(axis, None).maybe_clamp(*min_size, *max_size);
        let transferred = transfer(cross_preferred).get_abs(axis);
        let (mut min_content, mut max_content) = (None, None);
        let mut measure_bound = |constraint| {
            let cached = if constraint == AvailableSpace::MinContent { &mut min_content } else { &mut max_content };
            *cached.get_or_insert_with(|| measure(tree, axis, constraint, cross_size))
        };
        let mut content = |constraint| measure_content_size(constraint, &mut measure_bound);
        let available = stretch.get_abs(axis);
        if let Some(constraint) = preferred.get_abs(axis).content_size_constraint(available) {
            let used = if let Some(known) = known.get_abs(axis) {
                known
            } else if let Some(transferred) = transferred {
                // A definite opposite size transfers through the ratio. A non-replaced,
                // non-scrollable box can still grow to its automatic content minimum.
                // https://www.w3.org/TR/css-sizing-4/#aspect-ratio-minimum
                if automatic_minimum.get_abs(axis) {
                    transferred.max(content(AvailableSpace::MinContent))
                } else {
                    transferred
                }
            } else {
                content(constraint)
            };
            *size = size.with_abs(axis, Some(used));
        }
        for (style, resolved) in [(minimum, &mut *min_size), (maximum, &mut *max_size)] {
            if let Some(constraint) = style.get_abs(axis).content_size_constraint(available) {
                let bound = transferred.unwrap_or_else(|| content(constraint));
                *resolved = resolved.with_abs(axis, Some(bound));
            }
        }
    }
    if ratio.is_some() && (preferred.width.is_content_sized() || preferred.height.is_content_sized()) {
        // Only fill a missing dimension: a parent may already have assigned the other axis.
        let dimensions = known.or(*size).maybe_clamp(*min_size, *max_size);
        if dimensions.width.is_none() != dimensions.height.is_none() {
            let mut derived = transfer(dimensions);
            if dimensions.height.is_none() && automatic_minimum.height {
                let content_height = measure(tree, AbsoluteAxis::Vertical, AvailableSpace::MinContent, dimensions);
                derived.height = derived.height.maybe_max(content_height);
            }
            *size = size.or(derived);
        }
    }
}

/// Resolve a shrink-to-fit width and its intrinsic limits before measuring the wrapped height.
pub(crate) fn resolve_shrink_to_fit_intrinsic_sizes(
    tree: &mut impl LayoutPartialTree,
    node: NodeId,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    known: Size<Option<f32>>,
    [size, min, max]: [&mut Size<Option<f32>>; 3],
) {
    let style = tree.get_core_container_style(node);
    let [preferred, minimum, maximum] = [style.size(), style.min_size(), style.max_size()];
    let needs_wrap_width = known.width.is_none()
        && size.width.is_none()
        && preferred.width.is_auto()
        && (minimum.width.is_content_sized()
            || maximum.width.is_content_sized()
            || [preferred, minimum, maximum].iter().any(|s| s.height.is_content_sized()));
    let margin = needs_wrap_width
        .then(|| style.margin().resolve_or_zero(parent.width, |v, b| tree.calc(v, b)).horizontal_axis_sum());
    drop(style);
    if let Some(margin) = margin {
        resolve_child_intrinsic_sizes(
            tree,
            node,
            parent,
            available,
            known,
            [size, min, max],
            Some(AbsoluteAxis::Vertical),
        );
        let cross = known.or(*size).maybe_clamp(*min, *max);
        let width = measure_content_size(available.width.maybe_sub(margin), |constraint| {
            tree.measure_child_size(
                node,
                cross,
                parent,
                available.map_width(|_| constraint),
                SizingMode::ContentSize,
                AbsoluteAxis::Horizontal,
                Line::FALSE,
            )
        });
        size.width = Some(width.maybe_clamp(min.width, max.width));
    }
    let skip_axis = needs_wrap_width.then_some(AbsoluteAxis::Horizontal);
    resolve_child_intrinsic_sizes(tree, node, parent, available, known, [size, min, max], skip_axis);
}

/// Measure the child's keyword-valued style sizes before the parent assigns its final size.
pub(crate) fn resolve_child_intrinsic_sizes(
    tree: &mut impl LayoutPartialTree,
    node: NodeId,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    known: Size<Option<f32>>,
    [size, min, max]: [&mut Size<Option<f32>>; 3],
    skip_axis: Option<AbsoluteAxis>,
) {
    let style = tree.get_core_container_style(node);
    let relevant = |property: Size<Dimension>| match skip_axis {
        Some(axis) => property.with_abs(axis, Dimension::auto()),
        None => property,
    };
    let styles = [style.size(), style.min_size(), style.max_size()].map(relevant);
    drop(style);
    resolve_intrinsic_sizes(
        tree,
        node,
        parent,
        available,
        styles,
        [size, min, max],
        known,
        |tree, axis, constraint, cross| {
            tree.measure_child_size(
                node,
                cross,
                parent,
                available.with_abs(axis, constraint),
                SizingMode::ContentSize,
                axis,
                Line::FALSE,
            )
        },
    );
}
