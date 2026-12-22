//! De stap "AI-model" met de kleine proefmodellen uit `tests/data` (gemaakt door
//! `tools/make_test_onnx.py`): geen getrainde modellen, wel de vorm van echte.

use std::path::PathBuf;

use nachtwacht_imaging::image::Image;
use nachtwacht_imaging::onnx::{self, Layout, Options, Range};

fn model(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(format!("{name}.onnx"))
}

/// Een glad verlopend beeld met wat structuur, waarden 0,1..0,7.
fn picture(w: usize, h: usize, ch: usize) -> Image {
    let mut img = Image::new(w, h, ch);
    for c in 0..ch {
        for y in 0..h {
            for x in 0..w {
                let v = 0.4
                    + 0.2 * ((x as f32) * 0.07 + c as f32).sin()
                    + 0.1 * ((y as f32) * 0.05).cos();
                img.data[(c * h + y) * w + x] = v;
            }
        }
    }
    img
}

/// 3×3-gemiddelde met gespiegelde rand, zoals het proefmodel het hoort te doen.
fn box3(img: &Image) -> Image {
    let (w, h) = (img.width, img.height);
    let mut out = img.clone();
    for c in 0..img.channels {
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let mut s = 0.0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        s += img.data[(c * h + y + dy - 1) * w + x + dx - 1];
                    }
                }
                out.data[(c * h + y) * w + x] = s / 9.0;
            }
        }
    }
    out
}

/// Grootste verschil, de buitenste `skip` pixels niet meegeteld.
fn max_diff(a: &Image, b: &Image, skip: usize) -> f32 {
    let (w, h) = (a.width, a.height);
    let mut m = 0f32;
    for c in 0..a.channels {
        for y in skip..h - skip {
            for x in skip..w - skip {
                let i = (c * h + y) * w + x;
                m = m.max((a.data[i] - b.data[i]).abs());
            }
        }
    }
    m
}

#[test]
fn reads_the_input_shape() {
    let a = onnx::inspect(&model("blur_nchw")).unwrap();
    assert_eq!((a.layout, a.channels, a.fixed), (Layout::Nchw, 3, None));
    assert_eq!(a.shape, "1×3×?×?");
    let b = onnx::inspect(&model("blur_nhwc_64")).unwrap();
    assert_eq!(
        (b.layout, b.channels, b.fixed),
        (Layout::Nhwc, 3, Some((64, 64)))
    );
    let c = onnx::inspect(&model("half_mono")).unwrap();
    assert_eq!((c.layout, c.channels), (Layout::Nchw, 1));
}

#[test]
fn tiled_result_equals_the_whole_image() {
    // 300×200 in tegels van 64 met overlap: zonder naden gelijk aan het gemiddelde over
    // het hele beeld
    let img = picture(300, 200, 3);
    let want = box3(&img);
    let opt = Options {
        tile: 64,
        overlap: 16,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("blur_nchw"), &opt).unwrap();
    assert_eq!((got.width, got.height, got.channels), (300, 200, 3));
    let d = max_diff(&got, &want, 1);
    assert!(d < 1e-5, "{d}");
}

#[test]
fn fixed_tile_and_other_axis_order() {
    let img = picture(150, 100, 3);
    let want = box3(&img);
    let got = onnx::run(&img, &model("blur_nhwc_64"), &Options::default()).unwrap();
    let d = max_diff(&got, &want, 1);
    assert!(d < 1e-5, "{d}");
}

#[test]
fn image_smaller_than_the_tile() {
    let img = picture(40, 30, 3);
    let want = box3(&img);
    let got = onnx::run(&img, &model("blur_nhwc_64"), &Options::default()).unwrap();
    assert_eq!((got.width, got.height), (40, 30));
    let d = max_diff(&got, &want, 1);
    assert!(d < 1e-5, "{d}");
}

#[test]
fn mono_image_through_a_colour_model_and_back() {
    let img = picture(120, 90, 1);
    let want = box3(&img);
    let opt = Options {
        tile: 64,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("blur_nchw"), &opt).unwrap();
    assert_eq!(got.channels, 1);
    assert!(max_diff(&got, &want, 1) < 1e-5);
}

#[test]
fn colour_image_through_a_mono_model() {
    let img = picture(100, 80, 3);
    let opt = Options {
        tile: 64,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("half_mono"), &opt).unwrap();
    assert_eq!(got.channels, 3);
    for (a, b) in got.data.iter().zip(&img.data) {
        assert!((a - 0.5 * b).abs() < 1e-6);
    }
}

#[test]
fn range_minus_one_to_one() {
    // halveren in −1..1: v → (0,5·(2v−1)+1)/2 = v/2 + 0,25
    let img = picture(70, 70, 1);
    let opt = Options {
        tile: 64,
        range: Range::MinEen,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("half_mono"), &opt).unwrap();
    for (a, b) in got.data.iter().zip(&img.data) {
        assert!((a - (0.5 * b + 0.25)).abs() < 1e-6);
    }
}

#[test]
fn a_small_unet_runs() {
    // de lagen van echte netwerken: Conv, Relu, MaxPool, ConvTranspose, Resize, Concat
    let img = picture(200, 140, 3);
    let opt = Options {
        tile: 96,
        overlap: 16,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("unet_klein"), &opt).unwrap();
    assert_eq!((got.width, got.height, got.channels), (200, 140, 3));
    assert!(got
        .data
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    // het doet iets, en twee keer draaien geeft hetzelfde
    assert!(max_diff(&got, &img, 0) > 0.01);
    let again = onnx::run(&img, &model("unet_klein"), &opt).unwrap();
    assert_eq!(got, again);
}

#[test]
fn linear_image_is_stretched_and_restored() {
    // een donker lineair beeld met waarden boven 1 en onder het zwartpunt: een model dat
    // niets verandert (gemiddelde van een vlak beeld) laat het beeld precies zoals het was
    let mut img = Image::new(96, 96, 3);
    img.data.iter_mut().for_each(|v| *v = 0.02);
    let opt = Options {
        tile: 64,
        stretch: true,
        ..Options::default()
    };
    let got = onnx::run(&img, &model("blur_nchw"), &opt).unwrap();
    for (a, b) in got.data.iter().zip(&img.data) {
        assert!((a - b).abs() < 1e-5, "{a} {b}");
    }
    // en met een ster erin blijft het resultaat eindig en in de buurt
    img.data[40 * 96 + 40] = 1.4;
    let got = onnx::run(&img, &model("blur_nchw"), &opt).unwrap();
    assert!(got.data.iter().all(|v| v.is_finite()));
    assert!(got.data[40 * 96 + 40] < 1.4);
    assert!((got.data[10 * 96 + 10] - 0.02).abs() < 1e-5);
}

#[test]
fn clear_errors() {
    let img = picture(80, 80, 3);
    let opt = Options::default();
    let e = onnx::run(&img, &model("bestaat-niet"), &opt).unwrap_err();
    assert!(e.contains("bestaat niet"), "{e}");
    let dir = tempfile::tempdir().unwrap();
    let junk = dir.path().join("rommel.onnx");
    std::fs::write(&junk, b"dit is geen model").unwrap();
    let e = onnx::run(&img, &junk, &opt).unwrap_err();
    assert!(e.contains("geen leesbaar ONNX-model"), "{e}");
    let e = onnx::run(&img, &model("krimpt"), &opt).unwrap_err();
    assert!(e.contains("niet de grootte van de invoer"), "{e}");
}

mod step {
    use super::{model, picture};
    use nachtwacht_imaging::onnx::Range;
    use nachtwacht_imaging::workflow::{AiRol, FlowState, Kind, StarBlend, Step};

    fn ai(name: &str, rol: AiRol) -> Step {
        Step::AiModel {
            model: model(name).to_string_lossy().into_owned(),
            rol,
            tegel: 64,
            overlap: 16,
            bereik: Range::NulEen,
            rekken: true,
            hoeveelheid: 1.0,
        }
    }

    #[test]
    fn starless_role_sets_the_stars_aside_and_back() {
        // een vlak beeld met een paar heldere punten: het 5×5-minimum haalt ze weg
        let mut img = picture(160, 120, 3);
        img.data.iter_mut().for_each(|v| *v = 0.05 + 0.1 * *v);
        for (x, y) in [(40, 30), (100, 80), (130, 20)] {
            for c in 0..3 {
                img.data[(c * 120 + y) * 160 + x] = 0.9;
            }
        }
        for linear in [true, false] {
            let mut st = FlowState::new(linear);
            let out = ai("min5_nchw", AiRol::Sterloos)
                .apply(&img, &mut st, 1.0)
                .unwrap();
            assert!(out.data[30 * 160 + 40] < 0.2, "ster niet weg");
            let layer = st.stars.as_ref().expect("sterrenlaag");
            assert_eq!(layer.linear, linear);
            assert!(layer.image.data[30 * 160 + 40] > 0.5);
            let back = Step::SterrenTerug {
                hoeveelheid: 1.0,
                menging: StarBlend::Automatisch,
            }
            .apply(&out, &mut st, 1.0)
            .unwrap();
            let d = back
                .data
                .iter()
                .zip(&img.data)
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            assert!(d < 1e-4, "lineair {linear}: {d}");
        }
    }

    #[test]
    fn amount_blends_with_the_original() {
        let img = picture(80, 80, 1);
        let mut step = ai("half_mono", AiRol::Beeld);
        if let Step::AiModel {
            hoeveelheid,
            rekken,
            ..
        } = &mut step
        {
            *hoeveelheid = 0.5;
            *rekken = false;
        }
        let out = step.apply(&img, &mut FlowState::new(false), 1.0).unwrap();
        for (a, b) in out.data.iter().zip(&img.data) {
            assert!((a - 0.75 * b).abs() < 1e-6);
        }
    }

    #[test]
    fn no_model_chosen_is_a_clear_error_and_the_step_survives_json() {
        let step = Kind::AiModel.default_step();
        let e = step
            .apply(&picture(64, 64, 3), &mut FlowState::new(true), 1.0)
            .unwrap_err();
        assert!(e.contains("kies eerst een modelbestand"), "{e}");
        let json = serde_json::to_string(&ai("blur_nchw", AiRol::Sterloos)).unwrap();
        assert!(
            json.contains("\"rol\":\"sterloos\"") && json.contains("\"bereik\":\"0..1\""),
            "{json}"
        );
        let again: Step = serde_json::from_str(&json).unwrap();
        assert_eq!(again, ai("blur_nchw", AiRol::Sterloos));
    }
}
