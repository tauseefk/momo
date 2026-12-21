//! During a pinch GPUI reports the cursor, so track the two fingers' midpoint
//! separately and ignore any simultaneous wheel events.

use std::{cell::Cell, ptr::NonNull, rc::Rc};

use anyhow::{Context as _, Result};
use block2::RcBlock;
use gpui::{
    App, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, ScrollSource, Subscription,
    Window, point,
};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventPhase, NSEventType, NSTouchPhase, NSTouchType, NSTouchTypeMask,
    NSView, NSWindow,
};
use objc2_core_graphics::CGDisplayScreenSize;
use wgpu::rwh::{HasWindowHandle, RawWindowHandle};

pub struct Trackpad {
    window: Retained<NSWindow>,
    pan: Rc<Pan>,
    _listeners: Subscription,
}

impl Trackpad {
    pub fn cancel_pinch(&self) {
        self.pan.magnify(NSEventPhase::Cancelled);
    }

    pub fn ignore_wheel(&self) -> bool {
        // GPUI maps both momentum and active motion to TouchPhase::Moved.
        self.pan.pinching.get()
            || self.window.currentEvent().is_some_and(|event| {
                event.r#type() == NSEventType::ScrollWheel
                    && event.momentumPhase() != NSEventPhase::None
            })
    }
}

fn display_scale(window: &Window, cx: &App) -> f64 {
    let Some(display) = window.display(cx) else {
        return 1.;
    };
    let id = u32::try_from(u64::from(display.id())).expect("macOS display IDs are u32");
    let mm = CGDisplayScreenSize(id);
    // The diagonal works in either orientation, including rotated external displays.
    let diagonal = Point::from(display.bounds().size).magnitude();
    pan_scale(diagonal, mm.width.hypot(mm.height))
}

fn pan_scale(screen_points: f64, screen_mm: f64) -> f64 {
    // NSTouch.deviceSize uses 72 points per inch. GPUI uses logical display points.
    if screen_mm > 0. {
        screen_points / screen_mm * (25.4 / 72.)
    } else {
        1.
    }
}

struct Pan {
    pinching: Cell<bool>,
    previous: Cell<Option<Point<f64>>>,
    scale: Cell<f64>,
}

impl Pan {
    const fn new(scale: f64) -> Self {
        Self {
            pinching: Cell::new(false),
            previous: Cell::new(None),
            scale: Cell::new(scale),
        }
    }

    fn magnify(&self, phase: NSEventPhase) {
        match phase {
            NSEventPhase::Began => self.pinching.set(true),
            NSEventPhase::Ended | NSEventPhase::Cancelled => self.pinching.set(false),
            _ => return,
        }
        self.previous.set(None);
    }

    fn update(
        &self,
        contacts: impl IntoIterator<Item = (Point<f64>, NSTouchPhase)>,
    ) -> Option<Point<Pixels>> {
        let previous = self.previous.take();
        let mut contacts = contacts.into_iter();
        let (a, first) = contacts.next()?;
        let (b, second) = contacts.next()?;
        if contacts.next().is_some() {
            return None;
        }
        let center = (a + b) / 2.;
        self.previous.set(Some(center));
        // A finger can be replaced in one event without the count ever changing.
        if (first | second).contains(NSTouchPhase::Began) {
            return None;
        }
        previous
            .filter(|&old| old != center)
            .map(|old| ((center - old) * self.scale.get()).map(Pixels::from))
    }
}

pub(super) fn install(window: &Window, cx: &App) -> Result<Trackpad> {
    let handle = HasWindowHandle::window_handle(window)?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        anyhow::bail!("Expected an AppKit window");
    };
    // SAFETY: The borrowed AppKit handle points to GPUI's live NSView on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.setAllowedTouchTypes(view.allowedTouchTypes() | NSTouchTypeMask::Indirect);
    let native = view.window().context("Missing trackpad target window")?;
    let target = window.to_async(cx);
    let pan = Rc::new(Pan::new(display_scale(window, cx)));
    let display = window.observe_window_display({
        let pan = pan.clone();
        move |window, cx| pan.scale.set(display_scale(window, cx))
    });
    let gesture_window = native.clone();
    let gesture_pan = pan.clone();
    let handler = RcBlock::new(move |raw: NonNull<NSEvent>| {
        // SAFETY: AppKit lends the event for the duration of this main-thread callback.
        let event = unsafe { raw.as_ref() };
        let pan = &gesture_pan;
        if event.windowNumber() != gesture_window.windowNumber() || !gesture_window.isKeyWindow() {
            pan.magnify(NSEventPhase::Cancelled);
            return raw.as_ptr();
        }
        if event.r#type() == NSEventType::Magnify {
            pan.magnify(event.phase());
            return raw.as_ptr();
        }
        if !pan.pinching.get() {
            return raw.as_ptr();
        }
        let touches = event.touchesMatchingPhase_inView(NSTouchPhase::Touching, None);
        let contacts = touches
            .iter()
            .filter(|t| t.r#type() == NSTouchType::Indirect && !t.isResting())
            .map(|t| {
                let p = t.normalizedPosition();
                let size = t.deviceSize();
                // Trackpad positions start at bottom left; GPUI uses top left.
                (point(p.x * size.width, -p.y * size.height), t.phase())
            });
        if let Some(delta) = pan.update(contacts) {
            let _ = target.clone().update(|window, cx| {
                let event = ScrollEvent {
                    position: window.mouse_position(),
                    delta: ScrollDelta::Pixels(delta),
                    source: ScrollSource::Touch,
                    modifiers: window.modifiers(),
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::Scroll(event), cx);
            });
        }
        raw.as_ptr()
    });
    // SAFETY: The local monitor returns every original event unchanged.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::Gesture | NSEventMask::Magnify,
            &handler,
        )
    }
    .context("Cannot listen for trackpad gestures")?;
    let gestures = Subscription::new(move || {
        // SAFETY: This is the matching monitor token, removed exactly once.
        unsafe { NSEvent::removeMonitor(&monitor) };
    });
    Ok(Trackpad {
        window: native,
        pan,
        _listeners: Subscription::join(display, gestures),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn pinch_tracks_the_midpoint_until_ended_or_cancelled() {
        let pan = Pan::new(1.);
        let pair = |x| {
            [
                (point(x, 0.), NSTouchPhase::Moved),
                (point(x + 50., 10.), NSTouchPhase::Moved),
            ]
        };
        for end in [NSEventPhase::Ended, NSEventPhase::Cancelled] {
            pan.magnify(NSEventPhase::Began);
            assert_eq!(pan.update(pair(100.)), None);
            pan.magnify(NSEventPhase::Changed);
            assert!(pan.pinching.get());
            assert_eq!(pan.update(pair(108.)), Some(point(px(8.), px(0.))));
            pan.magnify(end);
            assert!(!pan.pinching.get());
        }
    }

    #[test]
    fn pinch_centroid_travel_matches_physical_screen_distance() {
        let pan = Pan::new(pan_scale(1275., 254.)); // 10-inch display diagonal
        pan.magnify(NSEventPhase::Began);
        let pair = |x, y| {
            [
                (point(x, y), NSTouchPhase::Moved),
                (point(x + 80., y + 30.), NSTouchPhase::Moved),
            ]
        };
        assert_eq!(pan.update(pair(50., 90.)), None);
        // One inch right, half an inch up in screen coordinates.
        assert_eq!(
            pan.update(pair(122., 54.)),
            Some(point(px(127.5), px(-63.75)))
        );
        pan.scale.set(pan_scale(0., 0.));
        assert_eq!(pan.update(pair(122., 54.)), None);
        assert_eq!(pan.update(pair(118., 55.)), Some(point(px(-4.), px(1.))));
    }

    #[test]
    fn pan_only_tracks_motion_of_the_same_two_fingers() {
        let pan = Pan::new(1.);
        pan.magnify(NSEventPhase::Began);
        let finger = |x, y| (point(x, y), NSTouchPhase::Moved);
        let a = finger(20., 40.);
        let b = finger(160., 100.);
        assert_eq!(pan.update([a]), None);
        assert_eq!(pan.update([a, (b.0, NSTouchPhase::Began)]), None);
        assert_eq!(
            pan.update([b, finger(32., 36.)]),
            Some(point(px(6.), px(-2.)))
        );
        // A symmetric pinch changes the span, not the midpoint.
        assert_eq!(pan.update([finger(22., 36.), finger(170., 100.)]), None);
        assert_eq!(pan.update([b]), None);
        assert_eq!(pan.update([finger(260., 250.), b]), None);
        assert_eq!(pan.update([a, (b.0, NSTouchPhase::Began)]), None);
        assert_eq!(pan.update([a, b, finger(30., 95.)]), None);
        assert_eq!(pan.update([b, finger(90., 30.)]), None);
        assert_eq!(pan.update([]), None);
        assert_eq!(pan.update([a, b]), None);
        assert_eq!(
            pan.update([finger(19., 45.), finger(159., 105.)]),
            Some(point(px(-1.), px(5.)))
        );
    }
}
