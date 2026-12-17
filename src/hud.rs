// Override-redirect keeps this window out of i3's layout. An empty input
// shape lets clicks through, including when the pointer is over the meter.
use crate::indicator::State;
use anyhow::{Result, ensure};
use cairo::{Context, FontSlant, FontWeight, Format, ImageSurface};
use std::{
    f64::consts::PI,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::ConnectionExt as _,
        shape::{ConnectionExt as _, SK, SO},
        xproto::*,
    },
    rust_connection::RustConnection,
};

const W: u16 = 220;
const H: u16 = 44;
const BARS: usize = 15;

pub struct Hud {
    x: RustConnection,
    screen: usize,
    win: Window,
    gc: Gcontext,
    visible: bool,
    history: [u8; BARS],
    peak: u8,
    phase: f64,
    last: Instant,
    processing: bool,
}
impl Hud {
    pub fn new() -> Result<Self> {
        let (x, screen) = x11rb::connect(None)?;
        let s = &x.setup().roots[screen];
        ensure!(s.root_depth == 24 || s.root_depth == 32);
        let win = x.generate_id()?;
        let gc = x.generate_id()?;
        x.create_window(
            s.root_depth,
            win,
            s.root,
            0,
            0,
            W,
            H,
            0,
            WindowClass::INPUT_OUTPUT,
            s.root_visual,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0x201f30),
        )?
        .check()?;
        x.create_gc(gc, win, &CreateGCAux::new())?.check()?;
        let rows: Vec<_> = (0..H)
            .map(|y| {
                let r = H as f64 / 2.;
                let pad = (r - (r * r - (y as f64 + 0.5 - r).powi(2)).sqrt()).round() as u16;
                Rectangle {
                    x: pad as i16,
                    y: y as i16,
                    width: W - pad * 2,
                    height: 1,
                }
            })
            .collect();
        x.shape_rectangles(
            SO::SET,
            SK::BOUNDING,
            ClipOrdering::UNSORTED,
            win,
            0,
            0,
            &rows,
        )?
        .check()?;
        x.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[])?
            .check()?;
        Ok(Self {
            x,
            screen,
            win,
            gc,
            visible: false,
            history: [0; BARS],
            peak: 0,
            phase: 0.,
            last: Instant::now(),
            processing: false,
        })
    }

    fn position(&self) -> Result<()> {
        let s = &self.x.setup().roots[self.screen];
        let mut area = (0, 0, s.width_in_pixels as i32, s.height_in_pixels as i32);
        if let Ok(info) = self.x.randr_get_monitors(s.root, true)?.reply() {
            let focus = self.x.get_input_focus()?.reply()?.focus;
            let center = self.x.get_geometry(focus)?.reply().ok().and_then(|g| {
                self.x
                    .translate_coordinates(
                        focus,
                        s.root,
                        (g.width / 2) as i16,
                        (g.height / 2) as i16,
                    )
                    .ok()?
                    .reply()
                    .ok()
            });
            for m in info.monitors {
                let (x, y, w, h) = (m.x as i32, m.y as i32, m.width as i32, m.height as i32);
                if m.primary {
                    area = (x, y, w, h)
                }
                if center.as_ref().is_some_and(|p| {
                    (x..x + w).contains(&(p.dst_x as i32)) && (y..y + h).contains(&(p.dst_y as i32))
                }) {
                    area = (x, y, w, h);
                    break;
                }
            }
        }
        let (x, y, w, h) = area;
        self.x.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(x + (w - W as i32) / 2)
                .y(y + h - H as i32 - 52)
                .stack_mode(StackMode::ABOVE),
        )?;
        Ok(())
    }

    pub fn update(&mut self, state: &State) -> Result<()> {
        let processing = match state {
            State::Recording(level) => {
                self.peak = self.peak.max(*level);
                false
            }
            State::Processing => true,
            _ => {
                if self.visible {
                    self.x.unmap_window(self.win)?;
                    self.x.flush()?;
                    self.visible = false;
                }
                return Ok(());
            }
        };
        if !self.visible {
            self.position()?;
            self.history.fill(0);
            self.x.map_window(self.win)?;
            self.visible = true;
        } else if self.processing == processing && self.last.elapsed() < Duration::from_millis(45) {
            return Ok(());
        }
        self.processing = processing;
        self.last = Instant::now();
        self.phase += 0.26;
        self.history.rotate_left(1);
        self.history[BARS - 1] = std::mem::take(&mut self.peak);
        let mut surface = ImageSurface::create(Format::Rgb24, W.into(), H.into())?;
        let c = Context::new(&surface)?;
        c.set_source_rgb(0.115, 0.11, 0.17);
        c.paint()?;
        c.arc(22., 22., 21., PI / 2., 3. * PI / 2.);
        c.arc(198., 22., 21., -PI / 2., PI / 2.);
        c.close_path();
        c.set_source_rgb(0.31, 0.3, 0.4);
        c.set_line_width(1.);
        c.stroke()?;
        c.select_font_face("Noto Sans", FontSlant::Normal, FontWeight::Bold);
        c.set_font_size(13.);
        c.set_source_rgb(0.95, 0.94, 1.);
        c.move_to(38., 27.);
        c.show_text(if processing {
            "Transcribing"
        } else {
            "Recording"
        })?;
        if processing {
            c.set_source_rgb(0.75, 0.61, 1.)
        } else {
            c.set_source_rgb(0.41, 1., 0.74)
        }
        c.arc(23., 22., 4., 0., 2. * PI);
        c.fill()?;
        c.set_line_cap(cairo::LineCap::Round);
        c.set_line_width(2.7);
        for (i, v) in self.history.iter().enumerate() {
            let x = 133. + 4.6 * i as f64;
            let height = if processing {
                1. + 5. * (i as f64 * 0.45 - self.phase).sin().abs()
            } else {
                0.25 + *v as f64 * 2.45
            };
            c.move_to(x, 22. - height);
            c.line_to(x, 22. + height);
            c.stroke()?;
        }
        drop(c);
        self.x.put_image(
            ImageFormat::Z_PIXMAP,
            self.win,
            self.gc,
            W,
            H,
            0,
            0,
            0,
            self.x.setup().roots[self.screen].root_depth,
            &surface.data()?,
        )?;
        self.x.flush()?;
        Ok(())
    }
}
