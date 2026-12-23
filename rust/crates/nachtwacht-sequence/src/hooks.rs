//! Eindacties buiten de apparatuur: de automatische verwerking van de nacht en een
//! meldingsmail. Achter een trait, zodat tests en het proefdraaien niets echt stapelen of
//! versturen.

use std::path::Path;
use std::sync::Mutex;

use nachtwacht_core::mail::{self, MailConfig};
use nachtwacht_core::push;
use nachtwacht_core::settings::Settings;
use nachtwacht_i18n::tr;
use nachtwacht_imaging::{night, session};

/// Wat de engine aan het eind van de nacht buiten de apparatuur doet.
pub trait EndHooks: Send + Sync {
    /// De automatische verwerking van de opnames in `night_dir` (per doel stapelen, afwerken
    /// en mailen zoals bij *Automatisch*). Geeft een korte samenvatting.
    fn process_night(&self, night_dir: &Path, say: &mut dyn FnMut(&str)) -> Result<String, String>;
    /// Een korte mail (zonder shell of extern programma).
    fn notify(&self, subject: &str, body: &str) -> Result<(), String>;
    /// Een melding op de telefoon, als de gebruiker die voor deze soort wil. Mag even duren:
    /// de engine roept dit op een eigen draad aan.
    fn push(&self, _event: push::Event, _title: &str, _body: &str) {}
}

/// De echte eindacties met de instellingen van de gebruiker: `night::run` uit
/// `nachtwacht-imaging` met de instellingen van *Automatisch* (`nacht`) en *Stapelen*
/// (`stapelen`), masters uit `<gegevensmap>/masters`, mail met `mail`.
pub struct SettingsHooks {
    pub settings: Settings,
}

impl SettingsHooks {
    pub fn new(settings: Settings) -> Self {
        Self { settings }
    }

    fn mail_config(&self) -> Result<MailConfig, String> {
        MailConfig::from_settings(&self.settings.data["mail"])
            .ok_or_else(|| tr!("Niet gemaild: vul de mailserver en ontvanger in.").to_string())
    }
}

impl EndHooks for SettingsHooks {
    fn process_night(&self, night_dir: &Path, say: &mut dyn FnMut(&str)) -> Result<String, String> {
        let s = &self.settings;
        let cfg = night::NightConfig::from_settings(&s.data["nacht"]);
        let opts = night::NightOptions {
            workflow: cfg.workflow(&s.data["bewerken"]),
            finish: cfg.finish,
            force: false,
            stack: session::Options::from_json(s.data.get("stapelen")),
            cancel: None,
            project_root: cfg
                .projects
                .then(|| night_dir.parent().map(Path::to_path_buf))
                .flatten(),
        };
        let mut lib = session::Library::open(nachtwacht_core::settings::user_dir().join("masters"));
        let res = night::run(night_dir, &mut lib, &opts, |m| say(m))?;
        let (subject, body) = night::summary(&res);
        if cfg.mail {
            match self.mail_config() {
                Ok(mc) => {
                    let mut att = vec![];
                    for p in res.mail_images() {
                        if let Ok(a) = mail::Attach::file(&p) {
                            if (a.data.len() as u64) < mail::MAX_ATTACHMENT {
                                att.push(a);
                            }
                        }
                    }
                    match mail::send(&mc, &subject, &body, att) {
                        Ok(()) => say(&tr!("Verstuurd naar {a}", a = mc.to.join(", "))),
                        Err(e) => say(&tr!("Mailen mislukt: {e}", e = e)),
                    }
                }
                Err(e) => say(&e),
            }
        }
        Ok(subject)
    }

    fn notify(&self, subject: &str, body: &str) -> Result<(), String> {
        let mc = self.mail_config()?;
        mail::send(&mc, subject, body, Vec::new())
    }

    fn push(&self, event: push::Event, title: &str, body: &str) {
        let cfg = push::PushConfig::from_settings(&self.settings.data["meldingen"]);
        if cfg.wants(event) {
            // een mislukte melding mag de nacht niet storen
            let _ = push::send(&cfg, event, title, body);
        }
    }
}

/// Doet niets en onthoudt wat er gevraagd is (proefdraaien en tests).
#[derive(Default)]
pub struct RecordingHooks {
    pub processed: Mutex<Vec<std::path::PathBuf>>,
    pub mails: Mutex<Vec<(String, String)>>,
    /// Meldingen voor de telefoon: soort, titel, tekst.
    pub pushes: Mutex<Vec<(push::Event, String, String)>>,
    /// Laat de verwerking mislukken met deze tekst.
    pub fail_processing: Option<String>,
}

impl EndHooks for RecordingHooks {
    fn process_night(&self, night_dir: &Path, say: &mut dyn FnMut(&str)) -> Result<String, String> {
        say(&tr!(
            "Verwerking (proef): {a}",
            a = night_dir.display().to_string()
        ));
        self.processed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(night_dir.to_path_buf());
        match &self.fail_processing {
            Some(e) => Err(e.clone()),
            None => Ok(tr!("proef").to_string()),
        }
    }

    fn notify(&self, subject: &str, body: &str) -> Result<(), String> {
        self.mails
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((subject.to_string(), body.to_string()));
        Ok(())
    }

    fn push(&self, event: push::Event, title: &str, body: &str) {
        self.pushes.lock().unwrap_or_else(|e| e.into_inner()).push((
            event,
            title.to_string(),
            body.to_string(),
        ));
    }
}
