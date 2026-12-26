use super::*;
use crate::release::{CHECK_INTERVAL, Target};

#[derive(Default)]
pub(super) struct Updates {
    checking: bool,
    last: Option<Instant>,
    result: Outcome,
}

#[derive(Default)]
enum Outcome {
    #[default]
    Unavailable,
    Failed,
    Waiting,
    Ready(PathBuf),
}

fn check() -> Outcome {
    if !Target::current().is_some_and(|target| target.managed_exe().is_ok()) {
        return Outcome::Unavailable;
    }
    match crate::updater::check_and_stage() {
        Ok(Some(dir)) => Outcome::Ready(dir),
        Ok(None) => Outcome::Waiting,
        Err(_) => Outcome::Failed,
    }
}

impl Updates {
    pub(super) fn description(&self, enabled: bool) -> &'static str {
        if !enabled {
            return "Zee won’t install updates automatically.";
        }
        if self.checking {
            return "Checking for signed updates…";
        }
        match self.result {
            Outcome::Unavailable => "Unavailable for this installation.",
            Outcome::Failed => "Update check failed. Zee will try again later.",
            Outcome::Waiting => "Only signed updates can install on quit.",
            Outcome::Ready(_) => "Update ready for the next clean exit.",
        }
    }

    pub(super) fn poll(&mut self, enabled: bool) {
        if !enabled {
            self.last = None;
            self.result = Outcome::Unavailable;
            return;
        }
        if self.checking
            || matches!(self.result, Outcome::Ready(_))
            || self.last.is_some_and(|t| t.elapsed() < CHECK_INTERVAL)
            || option_env!("ZEE_UPDATE_PUBLIC_KEY").is_none_or(|key| key.trim().is_empty())
        {
            return;
        }
        self.last = Some(Instant::now());
        self.checking = thread::Builder::new()
            .spawn(|| {
                let result = check();
                post(move |u| {
                    u.updates.complete(result, u.settings.auto_update);
                    u.redraw |= u.preferences && u.settings.auto_update;
                    Ok(())
                });
            })
            .is_ok();
        if !self.checking {
            self.result = Outcome::Failed;
        }
    }

    fn complete(&mut self, result: Outcome, enabled: bool) {
        self.checking = false;
        if enabled {
            self.result = result;
            self.last = Some(Instant::now());
        }
    }

    pub(super) fn staged(&self, home: &Path, enabled: bool) -> Option<&Path> {
        match &self.result {
            Outcome::Ready(dir) if enabled && Settings::load(home).auto_update => Some(dir),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_during_download_discards_late_results() {
        let mut updates = Updates {
            checking: true,
            last: Some(Instant::now()),
            ..Default::default()
        };
        updates.poll(false);
        updates.complete(Outcome::Ready("staged".into()), false);
        assert!(matches!(updates.result, Outcome::Unavailable));
        assert!(!updates.checking && updates.last.is_none());
    }

    #[test]
    fn recheck_saved_and_live_opt_out_before_installing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let file = home.join("settings.json");
        let mut updates = Updates::default();
        assert!(updates.staged(home, true).is_none());
        updates.result = Outcome::Ready(home.join("staged"));
        assert_eq!(
            updates.staged(home, true),
            Some(home.join("staged").as_path())
        );
        assert!(updates.staged(home, false).is_none());
        fs::write(&file, r#"{"auto_update":false}"#)?;
        assert!(updates.staged(home, true).is_none());
        fs::write(&file, "{")?;
        assert!(updates.staged(home, true).is_none());
        fs::write(&file, "{}")?;
        updates.poll(false);
        assert!(updates.staged(home, true).is_none());
        Ok(())
    }
}
