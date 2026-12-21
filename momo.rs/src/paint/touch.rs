use gpui::{Pixels, Point, TouchId, TouchPhase};

#[derive(Default)]
pub(super) struct Touches {
    contacts: Vec<(i32, Point<Pixels>)>,
    owner: Owner,
    control_id: TouchId,
}

#[derive(Default)]
enum Owner {
    #[default]
    Idle,
    Control,
    Drag,
    Pinch,
}

#[derive(Debug, PartialEq)]
pub(super) enum Gesture {
    Control(TouchId, TouchPhase),
    Drag(TouchPhase),
    Pinch {
        anchor: Point<Pixels>,
        pan: Point<Pixels>,
        delta: f32,
    },
    Ignore,
}

impl Touches {
    pub(super) const fn active(&self) -> bool {
        !self.contacts.is_empty() && matches!(self.owner, Owner::Drag | Owner::Pinch)
    }

    pub(super) fn reset(&mut self) -> Option<TouchId> {
        let control = !self.contacts.is_empty() && matches!(self.owner, Owner::Control);
        self.contacts.clear();
        control.then_some(self.control_id)
    }

    pub(super) fn update(
        &mut self,
        id: i32,
        phase: TouchPhase,
        position: Point<Pixels>,
        in_workspace: bool,
    ) -> Gesture {
        use TouchPhase::{Cancelled, Ended, Moved, Started};

        if phase == Started {
            self.contacts.push((id, position));
            if self.contacts.len() == 1 {
                self.owner = if in_workspace {
                    Owner::Drag
                } else {
                    // Browser pointer IDs can be reused. GPUI requires a fresh ID per touch.
                    self.control_id.0 += 1;
                    Owner::Control
                };
            } else {
                // A second finger cancels a pending stroke or button press exactly once.
                return match self.owner {
                    Owner::Drag => {
                        self.owner = Owner::Pinch;
                        Gesture::Drag(Cancelled)
                    }
                    Owner::Control => {
                        self.owner = Owner::Idle;
                        Gesture::Control(self.control_id, Cancelled)
                    }
                    Owner::Idle | Owner::Pinch => Gesture::Ignore,
                };
            }
        }

        let Some(index) = self.contacts.iter().position(|&(key, _)| key == id) else {
            return Gesture::Ignore;
        };
        let previous = self.contacts[index].1;
        match phase {
            Started => (),
            Moved => self.contacts[index].1 = position,
            Ended | Cancelled => {
                self.contacts.swap_remove(index);
            }
        }

        match self.owner {
            // GPUI synthesizes a tap at the release position, even across a button edge.
            Owner::Control if in_workspace => {
                self.owner = Owner::Idle;
                Gesture::Control(self.control_id, Cancelled)
            }
            Owner::Control => Gesture::Control(self.control_id, phase),
            Owner::Drag => Gesture::Drag(phase),
            Owner::Pinch if phase == Moved && self.contacts.len() == 2 => {
                let other = self.contacts[1 - index].1;
                let before = Pixels::from((previous - other).magnitude());
                let after = Pixels::from((position - other).magnitude());
                if before == Pixels::ZERO || after == Pixels::ZERO {
                    return Gesture::Ignore;
                }
                Gesture::Pinch {
                    anchor: (previous + other) * 0.5,
                    pan: (position - previous) * 0.5,
                    delta: after / before - 1.,
                }
            }
            Owner::Idle | Owner::Pinch => Gesture::Ignore,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Gesture::*, Touches};
    use gpui::{TouchId, TouchPhase::*, point, px};

    #[test]
    fn pinch_cancels_the_drag_and_only_a_fresh_touch_can_draw() {
        let mut touches = Touches::default();
        let a = point(px(120.), px(200.));
        let b = point(px(150.), px(240.));
        let c = point(px(180.), px(280.));
        assert_eq!(touches.update(7, Started, b, true), Drag(Started));
        assert_eq!(touches.update(7, Moved, a, true), Drag(Moved));
        assert_eq!(touches.update(3, Started, b, true), Drag(Cancelled));
        assert_eq!(
            touches.update(3, Moved, c, true),
            Pinch {
                anchor: point(px(135.), px(220.)),
                pan: point(px(15.), px(20.)),
                delta: 1.,
            }
        );
        assert_eq!(touches.update(7, Ended, a, true), Ignore);
        assert!(touches.active());
        assert_eq!(touches.update(3, Moved, b, true), Ignore);
        assert_eq!(touches.update(3, Ended, b, true), Ignore);
        assert!(!touches.active());
        assert_eq!(touches.update(3, Started, a, true), Drag(Started));
        assert_eq!(touches.update(3, Ended, a, true), Drag(Ended));
    }

    #[test]
    fn replacing_a_finger_resets_the_pinch_span() {
        let mut touches = Touches::default();
        let at = |x| point(px(x), px(150.));
        touches.update(1, Started, at(100.), true);
        touches.update(2, Started, at(200.), true);
        assert_eq!(touches.update(3, Started, at(300.), true), Ignore);
        assert_eq!(touches.update(1, Moved, at(140.), true), Ignore);
        assert_eq!(touches.update(2, Cancelled, at(200.), true), Ignore);
        assert_eq!(
            touches.update(1, Moved, at(220.), true),
            Pinch {
                anchor: at(220.),
                pan: point(px(40.), px(0.)),
                delta: -0.5,
            }
        );
        assert_eq!(touches.update(1, Moved, at(300.), true), Ignore);
        assert_eq!(touches.update(3, Moved, at(290.), true), Ignore);
    }

    #[test]
    fn a_pinch_on_a_control_neither_activates_it_nor_reaches_the_paper() {
        let mut touches = Touches::default();
        let at = point(px(170.), px(30.));
        assert_eq!(
            touches.update(1, Started, at, false),
            Control(TouchId(1), Started)
        );
        assert_eq!(
            touches.update(2, Started, at, true),
            Control(TouchId(1), Cancelled)
        );
        assert_eq!(touches.update(1, Moved, at, true), Ignore);
        assert_eq!(touches.update(2, Ended, at, true), Ignore);
        assert_eq!(touches.update(1, Cancelled, at, true), Ignore);
        assert_eq!(
            touches.update(1, Started, at, false),
            Control(TouchId(2), Started)
        );
        assert_eq!(
            touches.update(1, Ended, at, true),
            Control(TouchId(2), Cancelled)
        );
        touches.update(1, Started, at, false);
        assert_eq!(touches.reset(), Some(TouchId(3)));
        assert_eq!(touches.update(1, Started, at, true), Drag(Started));
        assert_eq!(touches.update(1, Cancelled, at, true), Drag(Cancelled));
        assert!(!touches.active());
    }
}
