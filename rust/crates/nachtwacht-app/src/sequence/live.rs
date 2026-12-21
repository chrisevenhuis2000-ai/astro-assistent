//! Live stapel tijdens een nacht: een werkdraad die elke goede light meteen bij de stapel van
//! dat doel legt ([`nachtwacht_imaging::livestack`]) en een voorbeeld terugstuurt.

use super::SeqMsg;
use eframe::egui;
use nachtwacht_imaging::livestack::LiveStack;
use nachtwacht_imaging::{stretch, subframes};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};

/// Breedte van het voorbeeld.
const PREVIEW: usize = 640;

pub struct Job {
    /// Doel, veld en set: een andere sleutel begint een nieuwe stapel.
    pub key: String,
    pub path: PathBuf,
    pub exposure_s: f64,
}

/// De stand na een opname.
pub struct Update {
    pub key: String,
    pub frames: usize,
    pub skipped: usize,
    pub exposure_s: f64,
    /// Hoeveel lager de ruis ongeveer is dan in één opname (√ van het aantal).
    pub gain: f32,
    /// Waarom de laatste opname niet meedeed.
    pub note: Option<String>,
    /// Voorbeeld (breedte, hoogte, RGBA); `None` als de stapel niet veranderde.
    pub rgba: Option<(usize, usize, Vec<u8>)>,
}

/// Wat het scherm van de live stapel weet.
#[derive(Default)]
pub struct LiveView {
    pub key: String,
    pub frames: usize,
    pub skipped: usize,
    pub exposure_s: f64,
    pub gain: f32,
    pub note: Option<String>,
    pub tex: Option<(egui::TextureHandle, (usize, usize))>,
}

impl LiveView {
    pub fn apply(&mut self, ctx: &egui::Context, u: Update) {
        if u.key != self.key {
            self.tex = None;
        }
        self.key = u.key;
        self.frames = u.frames;
        self.skipped = u.skipped;
        self.exposure_s = u.exposure_s;
        self.gain = u.gain;
        self.note = u.note;
        if let Some((w, h, px)) = u.rgba {
            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &px);
            let tex = ctx.load_texture("sequentie-live", img, egui::TextureOptions::LINEAR);
            self.tex = Some((tex, (w, h)));
        }
    }
}

fn preview(ls: &LiveStack) -> (usize, usize, Vec<u8>) {
    let l = subframes::Loaded {
        image: ls.image(),
        scale: 1.0,
        full: ls.size(),
    };
    let th = subframes::thumbnail(&l, PREVIEW);
    let n = th.width * th.height;
    let mut out = vec![255u8; n * 4];
    for c in 0..3 {
        let src = th.plane(c.min(th.channels - 1));
        // elk kanaal apart: dat haalt ook de kleur van de hemelachtergrond weg
        let s = stretch::auto_stf(src, -2.8, 0.2);
        let range = (s.highlights - s.shadows).max(1e-6);
        for (i, v) in src.iter().enumerate() {
            let x = stretch::mtf(s.midtones, ((v - s.shadows) / range).clamp(0.0, 1.0));
            out[i * 4 + c] = (x * 255.0 + 0.5) as u8;
        }
    }
    (th.width, th.height, out)
}

/// Start de werkdraad; hij stopt vanzelf als de zender wordt losgelaten.
pub fn spawn(tx: Sender<SeqMsg>, ctx: egui::Context) -> Sender<Job> {
    let (jtx, jrx) = channel::<Job>();
    std::thread::spawn(move || {
        let mut ls = LiveStack::new();
        let mut key = String::new();
        while let Ok(job) = jrx.recv() {
            if job.key != key {
                ls = LiveStack::new();
                key = job.key.clone();
            }
            let res = subframes::load(&job.path)
                .map_err(|e| e.to_string())
                .and_then(|l| ls.add(&l, job.exposure_s));
            // de winst die bij dit aantal opnames hoort; meten op de stapel zelf zou te
            // gunstig uitvallen, omdat het uitlijnen de fijne ruis al wat gladstrijkt
            let gain = (ls.frames.max(1) as f32).sqrt();
            let u = Update {
                key: key.clone(),
                frames: ls.frames,
                skipped: ls.skipped,
                exposure_s: ls.exposure_s,
                gain,
                note: res.as_ref().err().cloned(),
                rgba: (res.is_ok() && !ls.is_empty()).then(|| preview(&ls)),
            };
            if tx.send(SeqMsg::Live(Box::new(u))).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    jtx
}
