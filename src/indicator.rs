use anyhow::Result;
use std::{
    f32::consts::TAU,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub enum State {
    Idle,
    Recording(u8),
    Processing,
    Picking,
    Error(String),
}

const FRAMES: usize = 16;
const LEVELS: u8 = 5;

fn wave(phase: f32, amplitude: f32, color: &str) -> String {
    let mut points = String::new();
    for step in 0..=24 {
        let t = step as f32 / 24.;
        let envelope = (t * TAU / 2.).sin();
        let y = 9. + amplitude * envelope * (t * TAU * 1.65 - phase).sin();
        points.push_str(&format!("{:.1},{y:.1} ", 2. + 14. * t));
    }
    format!(
        r#"<polyline points="{points}" fill="none" stroke="{color}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#
    )
}

impl State {
    pub fn level(frame: &[i16]) -> Self {
        let peak = frame.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        Self::Recording(match peak {
            0..=350 => 0,
            351..=900 => 1,
            901..=2200 => 2,
            2201..=5500 => 3,
            _ => 4,
        })
    }

    fn design(&self, frame: usize) -> String {
        let phase = TAU * frame as f32 / FRAMES as f32;
        let angle = phase.to_degrees();
        match self{
            Self::Idle=>r##"<path d="M9 3.2A5.8 5.8 0 1 0 14.8 9" fill="none" stroke="#c9cedf" stroke-width="1.75" stroke-linecap="round"/><circle cx="13.4" cy="4.6" r="1.8" fill="#e4eaff"/>"##.into(),
            Self::Recording(level) => wave(phase, 1.8 + *level as f32 * 0.88, "#69ffbd"),
            Self::Processing=>format!(r##"<circle cx="9" cy="9" r="6.5" fill="none" stroke="#9572ff" stroke-width="2" opacity=".3"/><g transform="rotate({angle} 9 9)"><path d="M2.5 9 A6.5 6.5 0 0 1 15.5 9" fill="none" stroke="#be99ff" stroke-linecap="round" stroke-width="2"/><circle cx="15.5" cy="9" r="1.6" fill="#f0dcff"/></g><circle cx="9" cy="9" r="1.8" fill="#c09cff"/>"##),
            Self::Picking=>r##"<rect x="3.5" y="3.5" width="11" height="11" rx="3" fill="none" stroke="#87ceff" stroke-width="2"/>"##.into(),
            Self::Error(_)=>r##"<circle cx="9" cy="9" r="5" stroke="#ff8196" stroke-width="2" fill="none"/><circle cx="9" cy="9" r="1.5" fill="#ff8196"/>"##.into()
        }
    }

    pub fn path(&self, dir: &Path, frame: usize) -> PathBuf {
        let name = match self {
            Self::Idle => "idle".into(),
            Self::Picking => "shortcut".into(),
            Self::Error(_) => "error".into(),
            Self::Recording(level) => format!("listen-{level}-{frame}"),
            Self::Processing => format!("process-{frame}"),
        };
        dir.join(format!("silabro-{name}.svg"))
    }

    // Cache only synthetic frames. No audio samples or measurements go to disk.
    pub fn install(dir: &Path) -> Result<()> {
        let states = [
            Self::Idle,
            Self::Picking,
            Self::Error(String::new()),
            Self::Processing,
        ];
        for state in states.into_iter().chain((0..LEVELS).map(Self::Recording)) {
            let frames = if state.animated() { FRAMES } else { 1 };
            for frame in 0..frames {
                fs::write(
                    state.path(dir, frame),
                    format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18">{}</svg>"#,
                        state.design(frame)
                    ),
                )?;
            }
        }
        Ok(())
    }

    fn animated(&self) -> bool {
        matches!(self, Self::Recording(_) | Self::Processing)
    }

    pub fn advance(&self, pipe: &mut impl Write, dir: &Path, frame: &mut usize) -> Result<()> {
        if self.animated() {
            *frame = (*frame + 1) % FRAMES;
            writeln!(pipe, "icon:{}", self.path(dir, *frame).display())?;
        }
        Ok(())
    }

    pub fn render(
        &self,
        pipe: &mut impl Write,
        dir: &Path,
        label: &str,
        costs: &str,
    ) -> Result<()> {
        let hint = match self {
            Self::Idle => format!("Hold {label} to talk · {costs}"),
            Self::Recording(_) => "Listening · Release to type".into(),
            Self::Processing => "Processing · Mic off".into(),
            Self::Picking => "Press a shortcut within 10 seconds · Esc cancels".into(),
            Self::Error(msg) => msg.replace(['\r', '\n'], " "),
        };
        writeln!(
            pipe,
            "icon:{}\ntooltip:Silabro · {hint}",
            self.path(dir, 0).display()
        )?;
        pipe.flush()?;
        Ok(())
    }
}

#[test]
fn animation_is_bounded_and_idle_is_still() {
    let mut frame = 0;
    let mut pipe = Vec::new();
    let dir = Path::new("/tmp");
    State::Idle.advance(&mut pipe, dir, &mut frame).unwrap();
    assert!(pipe.is_empty());
    let loud = State::level(&[i16::MIN]);
    assert_ne!(loud.design(0), State::level(&[0]).design(0));
    for _ in 0..FRAMES {
        loud.advance(&mut pipe, dir, &mut frame).unwrap();
    }
    assert_eq!(frame, 0);
}
