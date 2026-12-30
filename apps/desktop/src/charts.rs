//! GPU-accelerated native `iced::widget::canvas` data visualizations.
//!
//! All charts render purely from real backend snapshot values — zero fabricated series.

use iced::mouse;
use iced::widget::canvas::{self, Cache, Canvas, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Size, Theme};

use crate::theme;

/// Single segment rendered in a segmented utilization bar or donut chart.
#[derive(Debug, Clone)]
pub(crate) struct ChartSegment {
    /// Numeric value (bytes).
    pub(crate) value: f64,
    /// Fill color.
    pub(crate) color: Color,
}

/// Rounded horizontal segmented bar visualizing used capacity across providers.
pub(crate) struct SegmentedBar {
    /// Segments ordered left-to-right.
    segments: Vec<ChartSegment>,
    /// Total denominator (known total capacity or sum of segments).
    total: f64,
    /// Track background color.
    track_color: Color,
}

impl SegmentedBar {
    /// Creates a new segmented capacity bar.
    #[must_use]
    pub(crate) fn new(segments: Vec<ChartSegment>, total: f64, track_color: Color) -> Self {
        Self {
            segments,
            total,
            track_color,
        }
    }
}

impl<M> canvas::Program<M> for SegmentedBar {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let h = bounds.height;
        let w = bounds.width;
        let radius = (h / 2.0).min(6.0);

        // Background track
        let track = Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), radius.into());
        frame.fill(&track, self.track_color);

        if self.total <= 0.0 || w <= 2.0 {
            return vec![frame.into_geometry()];
        }

        let gap = 2.0_f32;
        let mut x = 0.0_f32;
        let non_zero: Vec<&ChartSegment> = self.segments.iter().filter(|s| s.value > 0.0).collect();

        for (i, seg) in non_zero.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let raw_w = ((seg.value / self.total) * f64::from(w)) as f32;
            let seg_w = if i + 1 < non_zero.len() {
                (raw_w - gap).max(3.0)
            } else {
                raw_w.max(3.0)
            };
            let clamped_w = seg_w.min((w - x).max(0.0));
            if clamped_w <= 0.5 {
                break;
            }
            let r = (clamped_w / 2.0).min(radius);
            let rect =
                Path::rounded_rectangle(Point::new(x, 0.0), Size::new(clamped_w, h), r.into());
            frame.fill(&rect, seg.color);
            x += clamped_w + gap;
            if x >= w {
                break;
            }
        }

        vec![frame.into_geometry()]
    }
}

/// Renders a compact [`SegmentedBar`] element.
#[must_use]
pub(crate) fn segmented_bar<'a, M: 'a>(
    segments: Vec<ChartSegment>,
    total: f64,
    height: f32,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    Canvas::new(SegmentedBar::new(segments, total, t.surface_subtle))
        .width(Length::Fill)
        .height(height)
        .into()
}

/// Crisp donut ring visualizing storage utilization or category distribution.
pub(crate) struct DonutChart {
    segments: Vec<ChartSegment>,
    total: f64,
    track_color: Color,
    stroke_width: f32,
    cache: Cache,
}

impl DonutChart {
    /// Creates a new donut chart.
    #[must_use]
    pub(crate) fn new(
        segments: Vec<ChartSegment>,
        total: f64,
        track_color: Color,
        stroke_width: f32,
    ) -> Self {
        Self {
            segments,
            total,
            track_color,
            stroke_width,
            cache: Cache::new(),
        }
    }
}

impl<M> canvas::Program<M> for DonutChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
            let radius =
                (bounds.width.min(bounds.height) / 2.0 - self.stroke_width / 2.0 - 2.0).max(4.0);

            // Base ring
            let ring = Path::circle(center, radius);
            frame.stroke(
                &ring,
                Stroke::default()
                    .with_width(self.stroke_width)
                    .with_color(self.track_color),
            );

            if self.total <= 0.0 {
                return;
            }

            let mut start_angle = -std::f32::consts::FRAC_PI_2;
            let full_turn = std::f32::consts::TAU;
            let non_zero: Vec<&ChartSegment> =
                self.segments.iter().filter(|s| s.value > 0.0).collect();
            let gap = if non_zero.len() > 1 { 0.045 } else { 0.0 };

            for seg in non_zero {
                #[allow(clippy::cast_possible_truncation)]
                let sweep = ((seg.value / self.total) * f64::from(full_turn)) as f32;
                let visible = (sweep - gap).max(0.03);
                let arc = Path::new(|b| {
                    b.arc(canvas::path::Arc {
                        center,
                        radius,
                        start_angle: iced::Radians(start_angle),
                        end_angle: iced::Radians(start_angle + visible),
                    });
                });
                frame.stroke(
                    &arc,
                    Stroke::default()
                        .with_width(self.stroke_width)
                        .with_line_cap(canvas::LineCap::Butt)
                        .with_color(seg.color),
                );
                start_angle += sweep;
            }
        });
        vec![geom]
    }
}

/// Renders a [`DonutChart`] element sized squarely.
#[must_use]
pub(crate) fn donut_chart<'a, M: 'a>(
    segments: Vec<ChartSegment>,
    total: f64,
    size: f32,
    stroke_width: f32,
    dark: bool,
) -> Element<'a, M> {
    let t = theme::tokens(dark);
    Canvas::new(DonutChart::new(
        segments,
        total,
        t.surface_subtle,
        stroke_width,
    ))
    .width(size)
    .height(size)
    .into()
}

/// Compact thin horizontal capacity bar for sidebar accounts and provider cards.
#[must_use]
pub(crate) fn mini_capacity_bar<'a, M: 'a>(
    ratio: f32,
    bar_color: Color,
    dark: bool,
) -> Element<'a, M> {
    let clamped = ratio.clamp(0.0, 1.0);
    segmented_bar(
        vec![ChartSegment {
            value: f64::from(clamped),
            color: bar_color,
        }],
        1.0,
        4.0,
        dark,
    )
}
