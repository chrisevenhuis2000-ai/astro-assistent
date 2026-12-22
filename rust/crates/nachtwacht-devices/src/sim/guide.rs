//! De verbinding tussen de nagebootste PHD2 en de gesimuleerde wereld. Zonder deze schakel
//! leven ze los van elkaar; ermee klopt het geheel zoals in het echt: wolken, de dop of een
//! draaiende montering kosten de geleidester, geleiden haalt de periodieke fout uit de
//! opnames, een dither verschuift het beeld van de hoofdcamera, en slechte seeing maakt het
//! geleiden onrustiger.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use super::World;
use crate::phd2::fake::{FakePhd2, FakeState};
use crate::phd2::AppState;

/// Houdt een [`FakePhd2`] en een [`World`] gelijk zolang hij bestaat.
pub struct GuideLink {
    phd2: Arc<FakePhd2>,
    stop: Arc<AtomicBool>,
    /// Zoveel geleide-opnames is de ster nog weg op verzoek ([`GuideLink::lose_star`]).
    lost: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl GuideLink {
    /// Start een nagebootste PHD2 op een vrije poort bij deze wereld. `scale_arcsec` is de
    /// beeldschaal van de geleidecamera.
    pub fn start(world: World, scale_arcsec: f64) -> std::io::Result<GuideLink> {
        let mut st = FakeState::default();
        st.pixel_scale = Some(scale_arcsec);
        st.epoch0 = world.now().timestamp_millis() as f64 / 1000.0;
        st.profiles = vec![(1, "Simulator".into())];
        st.profile_id = 1;
        let phd2 = Arc::new(FakePhd2::start_on(0, st)?);
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicU64::new(0));
        let (p, s, l) = (phd2.clone(), stop.clone(), lost.clone());
        let thread = std::thread::Builder::new()
            .name("sim-geleiden".into())
            .spawn(move || {
                while !s.load(Ordering::SeqCst) {
                    couple(&world, &p, &l);
                    std::thread::sleep(Duration::from_millis(40));
                }
                world.set_guiding(None);
            })?;
        Ok(GuideLink {
            phd2,
            stop,
            lost,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.phd2.port()
    }

    pub fn phd2(&self) -> &FakePhd2 {
        &self.phd2
    }

    /// De geleidester is `frames` opnames kwijt, ook als het helder is (een vliegtuig, een tak).
    pub fn lose_star(&self, frames: u32) {
        self.lost.store(frames as u64, Ordering::SeqCst);
    }
}

impl Drop for GuideLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn couple(world: &World, phd2: &FakePhd2, lost: &AtomicU64) {
    let visible = world.guide_star_visible();
    let seeing = world.config().seeing_arcsec;
    let asked = lost.swap(0, Ordering::SeqCst) as u32;
    let guide = phd2.with(|s| {
        s.time_scale = nachtwacht_core::clock::rate();
        s.find_star_ok = visible;
        if asked > 0 {
            s.lose_star_frames = asked;
        } else if !visible {
            // steeds een paar opnames vooruit: zodra de ster terug is, gaat het geleiden verder
            s.lose_star_frames = s.lose_star_frames.max(2);
        }
        let scale = s.pixel_scale.unwrap_or(1.0);
        s.noise_px = (0.12 * seeing / scale).clamp(0.05, 1.5);
        // de rest na het corrigeren, per as
        (s.app == AppState::Guiding).then_some((
            (s.dithered.0 * scale, s.dithered.1 * scale),
            s.noise_px * scale * 1.1,
        ))
    });
    world.set_guiding(guide);
}
