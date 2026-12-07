//! A canvas: a dashboard a provider draws freely, for a game or anything else that
//! moves.
//!
//! The cell grid of [`crate::DashboardKind::Interactive`] is for text programs. A
//! canvas is for pictures. A provider that says `Interactive` and also answers
//! [`crate::Provider::canvas_spec`] (or `Plugin::canvas_spec`) with a
//! [`CanvasSpec`] gets a canvas instead of the grid:
//!
//! - **Once, on entering.** The app asks for the spec: the canvas's size, its
//!   sprites and its sounds. It loads them then, so a frame only names them.
//! - **Every frame.** The app sends a [`CanvasInput`] (what happened since the last
//!   frame, which keys are held, the time) and draws the [`CanvasFrame`] it gets
//!   back: a list of [`CanvasOp`]s, the [`SoundOp`]s to play, and what to say.
//!
//! The canvas is in its own units. With [`CanvasSize::Fit`] the app scales it to
//! the window and keeps its shape, with bars at the sides or above and below.
//! With [`CanvasSize::Fill`] a unit is a logical pixel of the window.
//!
//! **Keys.** Every key goes to the canvas, Escape included, with key up and
//! repeats. The app keeps double Ctrl+C (leave) and the tab keys. Space is
//! `Char(' ')`.
//!
//! **Speech.** A canvas has no rows for a screen reader to read, so say what
//! matters: [`CanvasFrame::announce`] is spoken once, and
//! [`CanvasFrame::description`] is what the screen reader finds when it looks.
//!
//! **Sound.** Clips are given once in the spec. [`SoundOp::Play`] starts one on a
//! voice (up to [`MAX_VOICES`]), with a gain and a pan, and the app mixes them.
//! There may be no audio device: a game must be playable without sound, and by
//! sound alone where it can.
//!
//! **Reduce motion.** [`CanvasInput::reduce_motion`] is the user's setting. A
//! game keeps its own speed, but background motion (stars, parallax, shaking)
//! should hold still.

use serde::{Deserialize, Serialize};

use crate::dashboard::{
    DashboardFrame, DashboardKeysym, DashboardMouseButton, DashboardMouseKind, DashboardPalette,
};

/// The most sprites a spec may have.
pub const MAX_SPRITES: usize = 256;
/// The most sounds a spec may have.
pub const MAX_SOUNDS: usize = 64;
/// How many sounds play at once. A `Play` on voice `MAX_VOICES` or above is dropped.
pub const MAX_VOICES: u8 = 16;
/// The most ops one frame may have. The rest are not drawn.
pub const MAX_OPS: usize = 20_000;
/// The largest sprite, in pixels on a side.
pub const MAX_SPRITE_SIDE: u32 = 4096;
/// The longest sound, in seconds.
pub const MAX_SOUND_SECONDS: u32 = 120;

/// What a canvas is, asked once as it opens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasSpec {
    pub size: CanvasSize,
    pub sprites: Vec<Sprite>,
    pub sounds: Vec<Sound>,
    /// Scale sprites smoothly (`true`, for photos and drawings) or keep their pixels
    /// sharp (`false`, for pixel art).
    pub smooth: bool,
    /// What the screen reader says as the canvas opens, and finds until a frame
    /// gives a description of its own: what this is and how it is played.
    pub description: String,
}

/// How big a canvas is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CanvasSize {
    /// This many units, scaled to fit the window with its shape kept.
    Fit { width: f32, height: f32 },
    /// The whole window below the header, a unit a logical pixel.
    Fill,
}

/// A picture a frame can draw by its `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sprite {
    pub id: u16,
    pub source: SpriteSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SpriteSource {
    /// A PNG or JPEG among the provider's own assets: `asset:<provider>/<file>`.
    /// A plugin may name only its own.
    Asset(String),
    /// Pixels made by the provider, `width * height * 4` bytes of RGBA, rows top
    /// down.
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    },
}

/// A clip a frame can play by its `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: u16,
    pub source: SoundSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SoundSource {
    /// A WAV file (PCM, 8 or 16 bit, mono or stereo, any rate) among the
    /// provider's own assets: `asset:<provider>/<file>`.
    Asset(String),
    /// Samples made by the provider: `channels` (1 or 2) interleaved at `rate`.
    Pcm {
        rate: u32,
        channels: u8,
        samples: Vec<i16>,
    },
}

/// What the app tells the canvas each frame.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CanvasInput {
    /// The canvas, in its units: the spec's size for `Fit`, the window's for `Fill`.
    pub width: f32,
    pub height: f32,
    /// Physical pixels per unit, for a provider that wants to draw lines exactly
    /// one pixel wide.
    pub px_per_unit: f32,
    /// Milliseconds since the frame before. Long after a pause, so a game should
    /// cap its step.
    pub dt_ms: u32,
    /// Milliseconds on the app's clock, which only goes forward.
    pub now_ms: u64,
    /// What happened since the frame before, in order.
    pub events: Vec<CanvasEvent>,
    /// The keys held down now. Empty when the window loses focus.
    pub held: Vec<DashboardKeysym>,
    /// The app's colours, on the first frame and when they change.
    pub palette: Option<DashboardPalette>,
    /// The user asked for less motion.
    pub reduce_motion: bool,
    /// The window has the keyboard. A game should pause when it does not.
    pub focused: bool,
}

/// One thing the user did.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CanvasEvent {
    KeyDown {
        key: DashboardKeysym,
        ctrl: bool,
        shift: bool,
        alt: bool,
        /// The key is held and the keyboard repeats it.
        repeat: bool,
    },
    KeyUp(DashboardKeysym),
    /// A click, a move or a wheel notch, at `x`, `y` in canvas units. A press
    /// outside the canvas (on the bars round it) is not sent.
    Mouse {
        kind: DashboardMouseKind,
        button: Option<DashboardMouseButton>,
        x: f32,
        y: f32,
    },
}

/// One thing to draw, in canvas units, in order: a later op is on top.
///
/// Colours are `0xRRGGBBAA`. A rotation is in turns (`0.25` is a quarter turn
/// clockwise) about the middle of what it turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CanvasOp {
    /// Fill the canvas.
    Clear(u32),
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: u32,
        /// Corner radius. Half the smaller side draws a circle or a pill.
        radius: f32,
        rotate: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: u32,
    },
    Sprite {
        id: u16,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        /// The part of the sprite to draw, in its pixels: `[x, y, w, h]`. `None`
        /// for all of it, which is what a sheet of frames does not want.
        src: Option<[f32; 4]>,
        /// Multiplies the sprite's colours. `0xFFFFFFFF` leaves it as it is, and the
        /// alpha fades it.
        tint: u32,
        rotate: f32,
        flip_x: bool,
    },
    /// One line of text, its top left at `x`, `y`, `size` units tall.
    Text {
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        text: String,
        align: TextAlign,
    },
    /// One line of text in a font of the computer's, for a page laid out to the
    /// letter. Since protocol 1.8.
    ///
    /// Unlike [`CanvasOp::Text`], `y` is the **baseline** and `size` is the **em**,
    /// as in a PDF, so a provider measuring with [`crate::fonts`] (feature
    /// `system-fonts`) places it exactly: the app finds `font` with the same
    /// [`crate::fonts::face`] and advances by the font's own widths. An empty `font`,
    /// or one not installed with no stand-in, is the app's DejaVu Sans Mono, every
    /// glyph [`crate::fonts::APP_FONT_ADVANCE`] of an em wide, as is a character the
    /// font lacks. `italic` with no italic face draws upright. `underline` draws the
    /// font's underline under the whole line.
    StyledText {
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        text: String,
        align: TextAlign,
        font: String,
        bold: bool,
        italic: bool,
        underline: bool,
    },
}

/// How [`CanvasFrame::styled_text`] draws a line: its font family (empty for the
/// app's) and style.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextStyle {
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// Where a line of text is put against its `x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextAlign {
    /// `x` is where it starts.
    #[default]
    Left,
    /// `x` is its middle.
    Center,
    /// `x` is where it ends.
    Right,
}

/// What to do with sound.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SoundOp {
    /// Play clip `clip` on `voice`, stopping what that voice played. `gain` is 0 to
    /// 1 (louder is clipped), `pan` -1 (left) to 1 (right).
    Play {
        clip: u16,
        voice: u8,
        gain: f32,
        pan: f32,
        looped: bool,
    },
    /// Change a playing voice's gain and pan, for something that moves.
    Set {
        voice: u8,
        gain: f32,
        pan: f32,
    },
    Stop {
        voice: u8,
    },
    StopAll,
}

/// One frame of a canvas.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CanvasFrame {
    pub ops: Vec<CanvasOp>,
    pub sounds: Vec<SoundOp>,
    /// Said once, now: a score, a hit, "game over".
    pub announce: Option<String>,
    /// What the screen reader finds when it looks at the canvas now, until a frame
    /// gives another: "lane middle, score 12, lives 2".
    pub description: Option<String>,
    /// Nothing moves until something happens: the app may stop asking for frames
    /// until a key, a click or a change of size or focus. A paused game says so.
    pub idle: bool,
    /// Close the canvas, as double Ctrl+C does.
    pub leave: bool,
}

impl CanvasFrame {
    pub fn clear(&mut self, color: u32) -> &mut Self {
        self.ops.push(CanvasOp::Clear(color));
        self
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) -> &mut Self {
        self.ops.push(CanvasOp::Rect {
            x,
            y,
            w,
            h,
            color,
            radius: 0.0,
            rotate: 0.0,
        });
        self
    }

    /// A filled circle of radius `r` round `cx`, `cy`.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) -> &mut Self {
        self.ops.push(CanvasOp::Rect {
            x: cx - r,
            y: cy - r,
            w: 2.0 * r,
            h: 2.0 * r,
            color,
            radius: r,
            rotate: 0.0,
        });
        self
    }

    pub fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: u32,
    ) -> &mut Self {
        self.ops.push(CanvasOp::Line {
            x1,
            y1,
            x2,
            y2,
            width,
            color,
        });
        self
    }

    /// All of sprite `id` in the box `x`, `y`, `w`, `h`, as it is.
    pub fn sprite(&mut self, id: u16, x: f32, y: f32, w: f32, h: f32) -> &mut Self {
        self.ops.push(CanvasOp::Sprite {
            id,
            x,
            y,
            w,
            h,
            src: None,
            tint: 0xFFFF_FFFF,
            rotate: 0.0,
            flip_x: false,
        });
        self
    }

    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        text: impl Into<String>,
    ) -> &mut Self {
        self.ops.push(CanvasOp::Text {
            x,
            y,
            size,
            color,
            text: text.into(),
            align: TextAlign::Left,
        });
        self
    }

    /// One line of `text` with its baseline at `y`, `size` the em, in `style`. See
    /// [`CanvasOp::StyledText`].
    pub fn styled_text(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        text: impl Into<String>,
        style: &TextStyle,
    ) -> &mut Self {
        self.ops.push(CanvasOp::StyledText {
            x,
            y,
            size,
            color,
            text: text.into(),
            align: TextAlign::Left,
            font: style.font.clone(),
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
        });
        self
    }

    pub fn play(&mut self, clip: u16, voice: u8, gain: f32, pan: f32) -> &mut Self {
        self.sounds.push(SoundOp::Play {
            clip,
            voice,
            gain,
            pan,
            looped: false,
        });
        self
    }

    pub fn say(&mut self, text: impl Into<String>) -> &mut Self {
        self.announce = Some(text.into());
        self
    }
}

/// What a canvas shows in an app too old to have canvases, which asks it for a
/// cell grid instead: `message`, in the middle. Return it from `dashboard_render`.
pub fn needs_newer_app(cols: u16, rows: u16, message: &str) -> DashboardFrame {
    let mut frame = DashboardFrame::empty(cols, rows);
    let width = message.chars().count() as u16;
    let col = cols.saturating_sub(width) / 2;
    frame.write_str(col, rows / 2, message, 0xFFFF_FFFF);
    frame
}

/// Why a spec cannot be used, before the app loads anything of it.
pub fn check_spec(spec: &CanvasSpec) -> Result<(), String> {
    if let CanvasSize::Fit { width, height } = spec.size
        && !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
    {
        return Err(format!("the canvas is {width} by {height}"));
    }
    if spec.sprites.len() > MAX_SPRITES {
        return Err(format!(
            "{} sprites, the most is {MAX_SPRITES}",
            spec.sprites.len()
        ));
    }
    if spec.sounds.len() > MAX_SOUNDS {
        return Err(format!(
            "{} sounds, the most is {MAX_SOUNDS}",
            spec.sounds.len()
        ));
    }
    for sprite in &spec.sprites {
        if let SpriteSource::Rgba {
            width,
            height,
            pixels,
        } = &sprite.source
        {
            if *width == 0 || *height == 0 || *width > MAX_SPRITE_SIDE || *height > MAX_SPRITE_SIDE
            {
                return Err(format!("sprite {} is {width} by {height}", sprite.id));
            }
            if pixels.len() as u64 != u64::from(*width) * u64::from(*height) * 4 {
                return Err(format!(
                    "sprite {} has {} bytes for {width} by {height}",
                    sprite.id,
                    pixels.len()
                ));
            }
        }
    }
    for sound in &spec.sounds {
        if let SoundSource::Pcm {
            rate,
            channels,
            samples,
        } = &sound.source
        {
            if !(1..=2).contains(channels) || !(4_000..=192_000).contains(rate) {
                return Err(format!(
                    "sound {} has {channels} channels at {rate} Hz",
                    sound.id
                ));
            }
            let most = u64::from(*rate) * u64::from(*channels) * u64::from(MAX_SOUND_SECONDS);
            if samples.len() as u64 > most {
                return Err(format!(
                    "sound {} is longer than {MAX_SOUND_SECONDS} seconds",
                    sound.id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CanvasSpec {
        CanvasSpec {
            size: CanvasSize::Fit {
                width: 320.0,
                height: 180.0,
            },
            sprites: vec![Sprite {
                id: 1,
                source: SpriteSource::Rgba {
                    width: 2,
                    height: 1,
                    pixels: vec![255; 8],
                },
            }],
            sounds: vec![Sound {
                id: 1,
                source: SoundSource::Pcm {
                    rate: 22_050,
                    channels: 1,
                    samples: vec![0; 100],
                },
            }],
            smooth: false,
            description: "a test".into(),
        }
    }

    #[test]
    fn a_good_spec_passes() {
        assert_eq!(check_spec(&spec()), Ok(()));
        let fill = CanvasSpec {
            size: CanvasSize::Fill,
            ..spec()
        };
        assert_eq!(check_spec(&fill), Ok(()));
    }

    #[test]
    fn a_spec_that_cannot_be_loaded_says_why() {
        let mut flat = spec();
        flat.size = CanvasSize::Fit {
            width: 0.0,
            height: 10.0,
        };
        assert!(check_spec(&flat).is_err());

        let mut short = spec();
        short.sprites[0].source = SpriteSource::Rgba {
            width: 2,
            height: 2,
            pixels: vec![0; 8],
        };
        assert!(check_spec(&short).unwrap_err().contains("8 bytes"));

        let mut surround = spec();
        surround.sounds[0].source = SoundSource::Pcm {
            rate: 48_000,
            channels: 6,
            samples: Vec::new(),
        };
        assert!(check_spec(&surround).is_err());

        let mut many = spec();
        many.sprites = (0..=MAX_SPRITES as u16)
            .map(|id| Sprite {
                id,
                source: SpriteSource::Asset("asset:x/a.png".into()),
            })
            .collect();
        assert!(check_spec(&many).is_err());
    }

    #[test]
    fn the_helpers_add_ops_in_order() {
        let mut f = CanvasFrame::default();
        f.clear(0x000000FF)
            .circle(10.0, 10.0, 4.0, 0xFF0000FF)
            .sprite(3, 0.0, 0.0, 8.0, 8.0)
            .text(1.0, 2.0, 12.0, 0xFFFFFFFF, "score 3")
            .play(2, 0, 0.5, -1.0)
            .say("go");
        assert_eq!(f.ops.len(), 4);
        assert!(matches!(
            f.ops[1],
            CanvasOp::Rect {
                x: 6.0,
                w: 8.0,
                radius: 4.0,
                ..
            }
        ));
        assert!(matches!(
            f.ops[2],
            CanvasOp::Sprite {
                id: 3,
                tint: 0xFFFF_FFFF,
                ..
            }
        ));
        assert_eq!(f.sounds.len(), 1);
        assert_eq!(f.announce.as_deref(), Some("go"));
    }

    #[test]
    fn an_old_app_sees_the_message_in_the_middle() {
        let f = needs_newer_app(20, 5, "update");
        assert_eq!(f.cell(7, 2).ch, 'u');
        assert_eq!(f.cell(12, 2).ch, 'e');
    }
}
