//! Gamepad input through `gilrs`: NES buttons for up to two players plus
//! navigation events for the menus.

use std::collections::{HashMap, HashSet};

use gilrs::{Axis, Button as Pad, EventType, GamepadId, Gilrs};
use nes_core::controller::Button;

/// Stick travel treated as a direction press.
const STICK_THRESHOLD: f32 = 0.55;

/// Menu actions produced by a controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Confirm,
    Back,
    PrevTab,
    NextTab,
    /// The PS/Xbox/Home button.
    Menu,
}

#[derive(Default)]
struct PadState {
    buttons: HashSet<Pad>,
    stick_x: f32,
    stick_y: f32,
}

pub struct Pads {
    gilrs: Option<Gilrs>,
    /// Pads in the order they appeared; the first two are players 1 and 2.
    order: Vec<GamepadId>,
    state: HashMap<GamepadId, PadState>,
    nav: Vec<Nav>,
}

impl Pads {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(gilrs) => Some(gilrs),
            Err(gilrs::Error::NotImplemented(gilrs)) => Some(gilrs),
            Err(_) => None,
        };
        let mut pads = Self {
            gilrs,
            order: Vec::new(),
            state: HashMap::new(),
            nav: Vec::new(),
        };
        if let Some(gilrs) = &pads.gilrs {
            let ids: Vec<GamepadId> = gilrs
                .gamepads()
                .filter(|(_, pad)| pad.is_connected())
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                pads.order.push(id);
                pads.state.insert(id, PadState::default());
            }
        }
        pads
    }

    /// Drains pending controller events. Call once per UI frame.
    pub fn poll(&mut self) {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };
        while let Some(event) = gilrs.next_event() {
            let id = event.id;
            match event.event {
                EventType::Connected => {
                    if !self.order.contains(&id) {
                        self.order.push(id);
                    }
                    self.state.entry(id).or_default();
                }
                EventType::Disconnected => {
                    self.order.retain(|other| *other != id);
                    self.state.remove(&id);
                }
                EventType::ButtonPressed(button, _) => {
                    self.state.entry(id).or_default().buttons.insert(button);
                    if let Some(nav) = nav_for_button(button) {
                        self.nav.push(nav);
                    }
                }
                EventType::ButtonReleased(button, _) => {
                    self.state.entry(id).or_default().buttons.remove(&button);
                }
                EventType::AxisChanged(axis, value, _) => {
                    let state = self.state.entry(id).or_default();
                    match axis {
                        Axis::LeftStickX => {
                            let before = state.stick_x;
                            state.stick_x = value;
                            if crossed(before, value, -1.0) {
                                self.nav.push(Nav::Left);
                            }
                            if crossed(before, value, 1.0) {
                                self.nav.push(Nav::Right);
                            }
                        }
                        Axis::LeftStickY => {
                            let before = state.stick_y;
                            state.stick_y = value;
                            if crossed(before, value, 1.0) {
                                self.nav.push(Nav::Up);
                            }
                            if crossed(before, value, -1.0) {
                                self.nav.push(Nav::Down);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Menu actions since the last call.
    pub fn take_nav(&mut self) -> Vec<Nav> {
        std::mem::take(&mut self.nav)
    }

    /// NES button bits (see [`Button::bit`]) held by `player` (0 or 1).
    pub fn mask(&self, player: usize) -> u8 {
        self.order
            .get(player)
            .and_then(|id| self.state.get(id))
            .map(|state| nes_mask(&state.buttons, state.stick_x, state.stick_y))
            .unwrap_or(0)
    }

    pub fn connected(&self) -> usize {
        self.order.len()
    }

    /// Names of connected controllers, in player order.
    pub fn names(&self) -> Vec<String> {
        let Some(gilrs) = &self.gilrs else {
            return Vec::new();
        };
        self.order
            .iter()
            .map(|id| gilrs.gamepad(*id).name().to_string())
            .collect()
    }

    pub fn available(&self) -> bool {
        self.gilrs.is_some()
    }
}

/// True when `value` has just moved past the threshold in `direction`.
fn crossed(before: f32, value: f32, direction: f32) -> bool {
    let was = before * direction >= STICK_THRESHOLD;
    let now = value * direction >= STICK_THRESHOLD;
    now && !was
}

fn nav_for_button(button: Pad) -> Option<Nav> {
    Some(match button {
        Pad::DPadLeft => Nav::Left,
        Pad::DPadRight => Nav::Right,
        Pad::DPadUp => Nav::Up,
        Pad::DPadDown => Nav::Down,
        Pad::South | Pad::Start => Nav::Confirm,
        Pad::East => Nav::Back,
        Pad::LeftTrigger => Nav::PrevTab,
        Pad::RightTrigger => Nav::NextTab,
        Pad::Mode => Nav::Menu,
        _ => return None,
    })
}

/// Maps held pad buttons and the left stick to NES controller bits.
///
/// The NES A and B keep their physical layout: A is the right face button
/// (East, with North as an alias) and B the bottom one (South, with West).
pub fn nes_mask(buttons: &HashSet<Pad>, stick_x: f32, stick_y: f32) -> u8 {
    let held = |pad: Pad| buttons.contains(&pad);
    let mut mask = 0;
    let mut set = |on: bool, button: Button| {
        if on {
            mask |= button.bit();
        }
    };
    set(held(Pad::East) || held(Pad::North), Button::A);
    set(held(Pad::South) || held(Pad::West), Button::B);
    set(held(Pad::Select), Button::Select);
    set(held(Pad::Start), Button::Start);
    set(held(Pad::DPadUp) || stick_y >= STICK_THRESHOLD, Button::Up);
    set(
        held(Pad::DPadDown) || stick_y <= -STICK_THRESHOLD,
        Button::Down,
    );
    set(
        held(Pad::DPadLeft) || stick_x <= -STICK_THRESHOLD,
        Button::Left,
    );
    set(
        held(Pad::DPadRight) || stick_x >= STICK_THRESHOLD,
        Button::Right,
    );
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(pads: &[Pad]) -> HashSet<Pad> {
        pads.iter().copied().collect()
    }

    #[test]
    fn face_buttons_keep_their_physical_layout() {
        assert_eq!(nes_mask(&held(&[Pad::East]), 0.0, 0.0), Button::A.bit());
        assert_eq!(nes_mask(&held(&[Pad::South]), 0.0, 0.0), Button::B.bit());
        assert_eq!(
            nes_mask(&held(&[Pad::East, Pad::South]), 0.0, 0.0),
            Button::A.bit() | Button::B.bit()
        );
    }

    #[test]
    fn dpad_and_stick_both_drive_the_direction_pad() {
        assert_eq!(nes_mask(&held(&[Pad::DPadUp]), 0.0, 0.0), Button::Up.bit());
        assert_eq!(nes_mask(&held(&[]), 0.9, 0.0), Button::Right.bit());
        assert_eq!(
            nes_mask(&held(&[]), -0.9, -0.8),
            Button::Left.bit() | Button::Down.bit()
        );
        // Small stick movement inside the dead zone does nothing.
        assert_eq!(nes_mask(&held(&[]), 0.3, -0.3), 0);
    }

    #[test]
    fn start_and_select_map_straight_across() {
        assert_eq!(
            nes_mask(&held(&[Pad::Start, Pad::Select]), 0.0, 0.0),
            Button::Start.bit() | Button::Select.bit()
        );
    }

    #[test]
    fn stick_presses_fire_once_per_flick() {
        assert!(crossed(0.0, 0.9, 1.0));
        assert!(!crossed(0.9, 1.0, 1.0));
        assert!(crossed(0.0, -0.9, -1.0));
        assert!(!crossed(0.0, 0.3, 1.0));
    }

    #[test]
    fn menu_buttons_navigate() {
        assert_eq!(nav_for_button(Pad::South), Some(Nav::Confirm));
        assert_eq!(nav_for_button(Pad::East), Some(Nav::Back));
        assert_eq!(nav_for_button(Pad::LeftTrigger), Some(Nav::PrevTab));
        assert_eq!(nav_for_button(Pad::Mode), Some(Nav::Menu));
        assert_eq!(nav_for_button(Pad::C), None);
    }
}
