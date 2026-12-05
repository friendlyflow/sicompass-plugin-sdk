//! The smallest game: a ball that bounces round a canvas, with a sound at each
//! wall, panned to where it hit. The arrow keys push it and Escape pauses it.
//!
//! The game itself is [`Ball::step`], a pure function of the time, so it is
//! tested without the app. [`Bounce::canvas_frame`] turns the app's input into
//! steps and the ball into drawing, sound and words.
//!
//! `src/main.rs` makes it the program; this library is what the tests use.

use sicompass_sdk::canvas::{
    self, CanvasEvent, CanvasFrame, CanvasInput, CanvasSize, CanvasSpec, Sound, SoundSource,
};
use sicompass_sdk::plugin::{
    DashboardKind, Descriptor, FfonElement, Frame, Plugin, PollResult, host,
};
use sicompass_sdk::{DashboardKeysym, DashboardPalette};

/// The canvas, in units. The app scales it to the window and keeps its shape.
pub const WIDTH: f32 = 320.0;
pub const HEIGHT: f32 = 180.0;
pub const RADIUS: f32 = 8.0;

/// How much faster an arrow key makes the ball, in units a second.
const PUSH: f32 = 40.0;
/// The longest step taken at once, so a stall does not throw the ball through a wall.
const MAX_STEP_MS: u32 = 50;
/// The bounce sound's clip.
const BLIP: u16 = 1;

/// A wall the ball hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wall {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ball {
    pub x: f32,
    pub y: f32,
    /// Units a second.
    pub vx: f32,
    pub vy: f32,
}

impl Ball {
    pub fn new() -> Ball {
        Ball {
            x: WIDTH / 2.0,
            y: HEIGHT / 2.0,
            vx: 90.0,
            vy: 60.0,
        }
    }

    /// Move for `seconds`, bouncing off the walls. Says the walls it hit.
    pub fn step(&mut self, seconds: f32) -> Vec<Wall> {
        let mut hit = Vec::new();
        self.x += self.vx * seconds;
        self.y += self.vy * seconds;
        if self.x < RADIUS {
            self.x = 2.0 * RADIUS - self.x;
            self.vx = self.vx.abs();
            hit.push(Wall::Left);
        } else if self.x > WIDTH - RADIUS {
            self.x = 2.0 * (WIDTH - RADIUS) - self.x;
            self.vx = -self.vx.abs();
            hit.push(Wall::Right);
        }
        if self.y < RADIUS {
            self.y = 2.0 * RADIUS - self.y;
            self.vy = self.vy.abs();
            hit.push(Wall::Top);
        } else if self.y > HEIGHT - RADIUS {
            self.y = 2.0 * (HEIGHT - RADIUS) - self.y;
            self.vy = -self.vy.abs();
            hit.push(Wall::Bottom);
        }
        // A push may have made it faster than one wall to the next in one step.
        self.x = self.x.clamp(RADIUS, WIDTH - RADIUS);
        self.y = self.y.clamp(RADIUS, HEIGHT - RADIUS);
        hit
    }

    /// Where it is, in words.
    pub fn side(&self) -> &'static str {
        match self.x / WIDTH {
            f if f < 1.0 / 3.0 => "left",
            f if f > 2.0 / 3.0 => "right",
            _ => "middle",
        }
    }
}

impl Default for Ball {
    fn default() -> Ball {
        Ball::new()
    }
}

/// A short blip at 660 Hz that fades out, as 16-bit samples at 22 050 Hz.
pub fn blip() -> Vec<i16> {
    let rate = 22_050.0;
    let len = (rate * 0.06) as usize;
    (0..len)
        .map(|i| {
            let t = i as f32 / rate;
            let fade = 1.0 - i as f32 / len as f32;
            ((t * 660.0 * std::f32::consts::TAU).sin() * fade * 12_000.0) as i16
        })
        .collect()
}

pub struct Bounce {
    ball: Ball,
    paused: bool,
    bounces: u32,
    /// The app's colours, sent on the first frame and when they change.
    palette: DashboardPalette,
}

impl Bounce {
    fn description(&self) -> String {
        format!(
            "ball {}, {}",
            self.ball.side(),
            host::translate_args(
                "bounce-bounces",
                &[("count".into(), self.bounces.to_string())]
            )
        )
    }
}

impl Plugin for Bounce {
    fn new() -> Self {
        Bounce {
            ball: Ball::new(),
            paused: false,
            bounces: 0,
            palette: DashboardPalette {
                background: 0x000000FF,
                text: 0xFFFFFFFF,
                header_sep: 0x444444FF,
                selected: 0x2D4F67FF,
                ext_search: 0x4A4A2AFF,
                scroll_search: 0x2A4A2AFF,
                error: 0xFF5555FF,
            },
        }
    }

    fn describe(&self) -> Descriptor {
        Descriptor {
            name: "bounce".into(),
            display_name: host::translate("bounce-display-name"),
            dashboard_kind: DashboardKind::Interactive,
            manual_dashboard_entry_allowed: true,
            ..Default::default()
        }
    }

    fn fetch(&mut self) -> Vec<FfonElement> {
        vec![FfonElement::new_str(host::translate("bounce-play"))]
    }

    fn poll(&mut self) -> PollResult {
        PollResult {
            at_root: true,
            dashboard_here: true,
            ..Default::default()
        }
    }

    fn current_path(&self) -> &str {
        "/"
    }

    /// What an app from before canvases shows.
    fn dashboard_render(&mut self, cols: u16, rows: u16) -> Frame {
        canvas::needs_newer_app(cols, rows, &host::translate("bounce-needs-newer-app")).into()
    }

    fn canvas_spec(&mut self) -> Option<CanvasSpec> {
        Some(CanvasSpec {
            size: CanvasSize::Fit {
                width: WIDTH,
                height: HEIGHT,
            },
            sprites: Vec::new(),
            sounds: vec![Sound {
                id: BLIP,
                source: SoundSource::Pcm {
                    rate: 22_050,
                    channels: 1,
                    samples: blip(),
                },
            }],
            smooth: true,
            description: self.description(),
        })
    }

    fn canvas_frame(&mut self, input: CanvasInput) -> CanvasFrame {
        if let Some(palette) = input.palette {
            self.palette = palette;
        }
        for event in &input.events {
            let CanvasEvent::KeyDown { key, .. } = *event else {
                continue;
            };
            match key {
                DashboardKeysym::Left => self.ball.vx -= PUSH,
                DashboardKeysym::Right => self.ball.vx += PUSH,
                DashboardKeysym::Up => self.ball.vy -= PUSH,
                DashboardKeysym::Down => self.ball.vy += PUSH,
                DashboardKeysym::Escape => self.paused = !self.paused,
                _ => {}
            }
        }
        // Away from the window it waits, and so does a paused game.
        let still = self.paused || !input.focused;
        let mut frame = CanvasFrame::default();
        if !still {
            // Less motion asked for: the same game, at half speed.
            let speed = if input.reduce_motion { 0.5 } else { 1.0 };
            let ms = input.dt_ms.min(MAX_STEP_MS);
            for wall in self.ball.step(ms as f32 / 1000.0 * speed) {
                self.bounces += 1;
                let pan = match wall {
                    Wall::Left => -1.0,
                    Wall::Right => 1.0,
                    Wall::Top | Wall::Bottom => self.ball.x / WIDTH * 2.0 - 1.0,
                };
                frame.play(BLIP, 0, 0.6, pan);
                if self.bounces.is_multiple_of(10) {
                    frame.say(host::translate_args(
                        "bounce-bounces",
                        &[("count".into(), self.bounces.to_string())],
                    ));
                }
            }
        }
        let p = self.palette;
        frame
            .clear(p.background)
            .circle(self.ball.x, self.ball.y, RADIUS, p.text)
            .text(6.0, 4.0, 12.0, p.text, self.bounces.to_string());
        frame.description = Some(self.description());
        frame.idle = still;
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(dt_ms: u32, events: Vec<CanvasEvent>) -> CanvasInput {
        CanvasInput {
            width: WIDTH,
            height: HEIGHT,
            px_per_unit: 4.0,
            dt_ms,
            now_ms: 0,
            events,
            held: Vec::new(),
            palette: None,
            reduce_motion: false,
            focused: true,
        }
    }

    fn key(key: DashboardKeysym) -> CanvasEvent {
        CanvasEvent::KeyDown {
            key,
            ctrl: false,
            shift: false,
            alt: false,
            repeat: false,
        }
    }

    #[test]
    fn the_ball_bounces_off_a_wall_and_stays_inside() {
        let mut ball = Ball {
            x: WIDTH - RADIUS - 1.0,
            y: 50.0,
            vx: 100.0,
            vy: 0.0,
        };
        assert_eq!(ball.step(0.05), vec![Wall::Right]);
        assert!(ball.vx < 0.0);
        assert!(ball.x <= WIDTH - RADIUS);
        // Far too fast for one step: still inside.
        let mut ball = Ball {
            vx: 1.0e6,
            ..Ball::new()
        };
        ball.step(1.0);
        assert!((RADIUS..=WIDTH - RADIUS).contains(&ball.x));
    }

    #[test]
    fn a_wall_is_heard_where_it_was_hit_and_the_canvas_is_described() {
        let mut game = Bounce::new();
        game.ball = Ball {
            x: RADIUS + 1.0,
            y: 50.0,
            vx: -100.0,
            vy: 0.0,
        };
        let frame = game.canvas_frame(input(50, Vec::new()));
        assert_eq!(
            frame.sounds,
            vec![canvas::SoundOp::Play {
                clip: BLIP,
                voice: 0,
                gain: 0.6,
                pan: -1.0,
                looped: false,
            }]
        );
        // Outside sicompass a translation is its own key.
        assert_eq!(
            frame.description.as_deref(),
            Some("ball left, bounce-bounces")
        );
        assert!(!frame.idle);
    }

    #[test]
    fn escape_pauses_it_and_a_paused_game_is_idle() {
        let mut game = Bounce::new();
        let before = game.ball;
        let frame = game.canvas_frame(input(16, vec![key(DashboardKeysym::Escape)]));
        assert!(frame.idle);
        assert_eq!(game.ball, before);
        let frame = game.canvas_frame(input(16, vec![key(DashboardKeysym::Escape)]));
        assert!(!frame.idle);
        assert_ne!(game.ball, before);
    }

    #[test]
    fn an_arrow_pushes_it_and_a_long_stall_is_a_short_step() {
        let mut game = Bounce::new();
        let vx = game.ball.vx;
        game.canvas_frame(input(0, vec![key(DashboardKeysym::Right)]));
        assert_eq!(game.ball.vx, vx + PUSH);
        let x = game.ball.x;
        game.canvas_frame(input(10_000, Vec::new()));
        assert!((game.ball.x - x).abs() <= game.ball.vx * 0.05 + 1e-3);
    }

    #[test]
    fn the_blip_is_short_and_fades_out() {
        let samples = blip();
        assert_eq!(samples.len(), 1323);
        assert!(samples[samples.len() - 5..].iter().all(|s| s.abs() < 200));
    }

    #[test]
    fn its_spec_passes_the_apps_checks() {
        let spec = Bounce::new().canvas_spec().unwrap();
        assert_eq!(canvas::check_spec(&spec), Ok(()));
    }
}
