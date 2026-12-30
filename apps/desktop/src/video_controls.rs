//! Pointer controls over the video only. The player clock drives idle hiding.
use super::*;
use crate::icons::Icon;
use iced::widget::{mouse_area, stack};
use std::time::{Duration, Instant};

const SKIP_MS: i64 = 10_000;
const HIDE_AFTER: Duration = Duration::from_millis(2500);

fn visible(activity: Option<Instant>, paused: bool, now: Instant) -> bool {
    activity.is_some_and(|last| paused || now.saturating_duration_since(last) < HIDE_AFTER)
}

fn circle(content: Element<'static, Msg>, size: u16, action: Action) -> Element<'static, Msg> {
    button(container(content).center_x(size).center_y(size))
        .padding(0)
        .on_press(Msg::Transport(action))
        .style(move |_, state| {
            let (opacity, edge) = match state {
                button::Status::Hovered => (0.86, 0.85),
                button::Status::Pressed => (0.96, 1.),
                _ => (0.68, 0.32),
            };
            button::Style {
                background: Some(Color::from_rgba8(12, 12, 20, opacity).into()),
                border: border::rounded(size / 2)
                    .width(1.)
                    .color(Color::from_rgba(1., 1., 1., edge)),
                text_color: Color::WHITE,
                ..Default::default()
            }
        })
        .into()
}

fn skip(forward: bool) -> Element<'static, Msg> {
    let (icon, delta) = if forward {
        (Icon::Forward, SKIP_MS)
    } else {
        (Icon::Rewind, -SKIP_MS)
    };
    let glyph = stack![
        icon.draw(32, false, false),
        container(
            text("10")
                .font(gallery::bold())
                .size(13)
                .color(Color::WHITE)
        )
        .padding(iced::Padding::default().top(4))
        .center_x(32)
        .center_y(32)
    ];
    circle(glyph.into(), 54, Action::SeekBy(delta))
}

pub(super) fn surface<'a>(
    video: Element<'a, Msg>,
    activity: Option<Instant>,
    paused: bool,
    seekable: bool,
) -> Element<'a, Msg> {
    let mut layers = stack![video];
    if visible(activity, paused, Instant::now()) {
        let icon = if paused { Icon::PlaySolid } else { Icon::Pause };
        let toggle = circle(icon.draw(30, false, false).into(), 66, Action::Toggle);
        let controls = if seekable {
            row![skip(false), toggle, skip(true)]
        } else {
            row![toggle]
        }
        .spacing(24)
        .align_y(Alignment::Center);
        layers = layers.push(container(controls).center_x(Fill).center_y(Fill));
    }
    // Child buttons capture presses before the surrounding surface. Seeking
    // therefore cannot also toggle playback, even when the controls overlap it.
    mouse_area(layers)
        .on_move(|_| Msg::Transport(Action::VideoHover(true)))
        .on_exit(Msg::Transport(Action::VideoHover(false)))
        .on_press(Msg::Transport(Action::Toggle))
        .interaction(iced::mouse::Interaction::Pointer)
        .into()
}

#[test]
fn idle_hiding_only_applies_during_playback() {
    let last = Instant::now();
    assert!(visible(Some(last), false, last));
    assert!(!visible(Some(last), false, last + HIDE_AFTER));
    assert!(visible(Some(last), true, last + HIDE_AFTER));
    assert!(!visible(None, true, last));
}

#[test]
fn video_clicks_emit_one_transport_command_in_both_layouts() {
    use iced::advanced::{Layout, Shell, clipboard, layout::Limits, widget::Tree};
    use iced::{
        Point, Rectangle,
        mouse::{Button, Cursor, Event},
    };
    let renderer = iced::Renderer::new(Font::DEFAULT, iced::Pixels(16.));
    for size in [Size::new(618., 271.), Size::new(1920., 950.)] {
        let center = Point::new(size.width / 2., size.height / 2.);
        let mut ui = surface(
            container("").center_x(Fill).center_y(Fill).into(),
            Some(Instant::now()),
            true,
            true,
        );
        let mut tree = Tree::new(ui.as_widget());
        let node = ui
            .as_widget()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut send = |position: Point, events: &[Event]| {
            let mut messages = vec![];
            for event in events {
                let _ = ui.as_widget_mut().on_event(
                    &mut tree,
                    iced::Event::Mouse(*event),
                    Layout::new(&node),
                    Cursor::Available(position),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &Rectangle::with_size(size),
                );
            }
            messages
        };
        let mut at = |offset: f32| {
            let position = Point::new(center.x + offset, center.y);
            let hover = send(position, &[Event::CursorMoved { position }]);
            assert!(matches!(
                &hover[..],
                [Msg::Transport(Action::VideoHover(true))]
            ));
            send(
                position,
                &[
                    Event::ButtonPressed(Button::Left),
                    Event::ButtonReleased(Button::Left),
                ],
            )
        };
        assert!(matches!(&at(0.)[..], [Msg::Transport(Action::Toggle)]));
        assert!(matches!(
            &at(-84.)[..],
            [Msg::Transport(Action::SeekBy(-10_000))]
        ));
        assert!(matches!(
            &at(84.)[..],
            [Msg::Transport(Action::SeekBy(10_000))]
        ));
        assert!(matches!(&at(150.)[..], [Msg::Transport(Action::Toggle)]));
        let outside = Point::new(-1., 0.);
        assert!(matches!(
            &send(outside, &[Event::CursorMoved { position: outside }])[..],
            [Msg::Transport(Action::VideoHover(false))]
        ));
    }
}
