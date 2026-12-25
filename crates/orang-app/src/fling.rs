//! trackpad momentum, wayland leaves it to the app

use eframe::egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase, Vec2, vec2};
use std::collections::VecDeque;

const TOP_SPEED: f32 = 5000.0;
const MIN_SPEED: f32 = 300.0;
/// points per second lost every second
const SLOWDOWN: f32 = 1500.0;

#[derive(Default)]
pub struct Fling {
    recent: VecDeque<(f64, Vec2)>,
    speed: Vec2,
    last: f64,
}

impl Fling {
    /// true while the list still moves
    pub fn step(&mut self, now: f64, input: &mut RawInput) -> bool {
        for e in &input.events {
            match e {
                Event::MouseWheel { source: MouseWheelSource::Momentum, .. } => return false,
                Event::MouseWheel { unit, delta, phase, .. } => {
                    self.speed = Vec2::ZERO;
                    match phase {
                        TouchPhase::Start => {
                            self.recent.clear();
                            self.recent.push_back((now, *delta));
                        }
                        TouchPhase::Move if *unit == MouseWheelUnit::Point => self.recent.push_back((now, *delta)),
                        TouchPhase::End => {
                            self.speed = self.lift(now);
                            self.last = now;
                        }
                        _ => self.recent.clear(),
                    }
                }
                Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. } => self.speed = Vec2::ZERO,
                _ => {}
            }
        }
        while self.recent.front().is_some_and(|(t, _)| now - t > 0.1) {
            self.recent.pop_front();
        }
        if self.speed == Vec2::ZERO {
            return false;
        }
        let dt = (now - self.last).clamp(0.0, 0.1) as f32;
        self.last = now;
        let before = self.speed.length();
        let after = (before - SLOWDOWN * dt).max(0.0);
        let moved = self.speed / before * (before + after) / 2.0 * dt;
        self.speed *= after / before;
        let event = |phase, delta| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta,
            phase,
            source: MouseWheelSource::Momentum,
            modifiers: Modifiers::NONE,
        };
        // egui doesnt smooth a started scroll again
        input.events.push(event(TouchPhase::Start, Vec2::ZERO));
        input.events.push(event(TouchPhase::Move, moved));
        true
    }

    fn lift(&mut self, now: f64) -> Vec2 {
        let recent = std::mem::take(&mut self.recent);
        let (Some(first), Some(last)) = (recent.iter().find(|r| now - r.0 <= 0.1), recent.back()) else { return Vec2::ZERO };
        // fingers that stopped before lifting mean no fling
        if now - last.0 > 0.05 {
            return Vec2::ZERO;
        }
        let sum: Vec2 = recent.iter().filter(|r| r.0 >= first.0).fold(Vec2::ZERO, |a, r| a + r.1);
        let v = sum / (now - first.0).max(0.016) as f32;
        let v = if v.y.abs() >= v.x.abs() { vec2(0.0, v.y) } else { vec2(v.x, 0.0) };
        if v.length() < MIN_SPEED { Vec2::ZERO } else { v.clamp(Vec2::splat(-TOP_SPEED), Vec2::splat(TOP_SPEED)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(phase: TouchPhase, y: f32) -> RawInput {
        let e = Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, y), phase, source: MouseWheelSource::Unknown, modifiers: Modifiers::NONE };
        RawInput { events: vec![e], ..Default::default() }
    }

    fn glide(wait: f64) -> f32 {
        let mut f = Fling::default();
        f.step(0.0, &mut wheel(TouchPhase::Start, -16.0));
        for i in 1..=5 {
            f.step(i as f64 * 0.016, &mut wheel(TouchPhase::Move, -16.0));
        }
        let mut now = 0.09 + wait;
        f.step(now, &mut wheel(TouchPhase::End, 0.0));
        let mut far = 0.0;
        for _ in 0..600 {
            now += 0.016;
            let mut input = RawInput::default();
            if !f.step(now, &mut input) {
                return far;
            }
            far += input.events.iter().map(|e| if let Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>();
        }
        panic!("the list never stopped");
    }

    #[test]
    fn a_quick_lift_keeps_the_list_moving() {
        assert!((-600.0..-200.0).contains(&glide(0.0)), "{}", glide(0.0));
        assert_eq!(glide(0.07), 0.0);
    }

    #[test]
    fn a_mouse_wheel_never_flings() {
        let mut f = Fling::default();
        let mut input = wheel(TouchPhase::Move, 0.0);
        if let Event::MouseWheel { unit, delta, .. } = &mut input.events[0] {
            (*unit, *delta) = (MouseWheelUnit::Line, vec2(0.0, -3.0));
        }
        assert!(!f.step(0.0, &mut input));
        assert!(!f.step(0.01, &mut wheel(TouchPhase::End, 0.0)));
    }
}
