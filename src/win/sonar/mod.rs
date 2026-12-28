//! SteelSeries Sonar's Game channel preset, through GG's local HTTP API.
//! See SPEC.md, Sonar implementation. Unverified against a live GG.

mod api;

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use api::{Client, Preset};

use crate::core::dimension::{Dimension, DimensionError, DimensionKind, DimensionState, Profile};

/// How long to wait before the one retry when the read-back after a select
/// disagrees; GG may apply the switch a moment after answering.
const VERIFY_RETRY_DELAY: Duration = Duration::from_millis(250);

/// The Game channel's preset names, sorted and deduplicated, for the
/// settings window's picker.
pub fn list_game_presets() -> Result<Vec<String>, DimensionError> {
    let mut names: Vec<String> = Client::new()
        .game_presets()?
        .into_iter()
        .map(|preset| preset.name)
        .collect();
    names.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    names.dedup();
    Ok(names)
}

/// The Sonar dimension. Touches only the Game channel.
pub struct Sonar {
    client: Client,
    /// Game preset id → name, from the last `/configs` fetch.
    names: HashMap<String, String>,
    /// Selected ids missing from `names` that already triggered a refetch, so a
    /// preset GG never lists does not trigger one on every poll.
    refetched: HashSet<String>,
    /// What the Game channel held before the first engage since a release.
    prior: Option<Preset>,
}

impl std::fmt::Debug for Sonar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sonar")
            .field("presets", &self.names.len())
            .field("prior", &self.prior)
            .finish_non_exhaustive()
    }
}

impl Default for Sonar {
    fn default() -> Self {
        Self::new()
    }
}

impl Sonar {
    pub fn new() -> Self {
        Self {
            client: Client::new(),
            names: HashMap::new(),
            refetched: HashSet::new(),
            prior: None,
        }
    }

    /// Fetch every Game preset (the large `/configs` call) and refresh the
    /// id → name cache.
    fn fetch_presets(&mut self) -> Result<Vec<Preset>, DimensionError> {
        let presets = self.client.game_presets()?;
        self.names = presets
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        log::debug!("Sonar: {} Game presets", presets.len());
        Ok(presets)
    }

    /// Name → preset: exact match first, then case-insensitive. Never guesses.
    fn resolve(&mut self, name: &str) -> Result<Preset, DimensionError> {
        let mut presets = self.fetch_presets()?;
        let lower = name.to_lowercase();
        let index = presets
            .iter()
            .position(|p| p.name == name)
            .or_else(|| presets.iter().position(|p| p.name.to_lowercase() == lower));
        if let Some(index) = index {
            return Ok(presets.swap_remove(index));
        }
        log::warn!("Sonar: GG has no Game preset {name:?}");
        Err(DimensionError::new(format!(
            "Sonar has no Game preset \"{name}\"."
        )))
    }

    /// The Game channel's current preset, with its name from the cache when the
    /// answer carries none. An id the cache does not know refetches the cache
    /// once (for a preset created since the last fetch), then never again.
    fn selected(&mut self) -> Result<Preset, DimensionError> {
        let selected = self.client.selected_game()?;
        if let Some(name) = selected.name {
            return Ok(Preset {
                id: selected.id,
                name,
            });
        }
        if !self.names.contains_key(&selected.id) && self.refetched.insert(selected.id.clone()) {
            self.fetch_presets()?;
        }
        let name = self.names.get(&selected.id).cloned().unwrap_or_else(|| {
            log::warn!(
                "Sonar: GG selected Game preset {}, which has no known name",
                selected.id
            );
            "Unknown preset".to_owned()
        });
        Ok(Preset {
            id: selected.id,
            name,
        })
    }

    /// Select `target` unless GG already uses it, then verify by reading back.
    fn switch_to(&mut self, target: &Preset, current: &Preset) -> Result<(), DimensionError> {
        if current.id == target.id {
            log::debug!("Sonar: GG already uses {:?}", target.name);
            return Ok(());
        }
        log::debug!("Sonar: {:?} → {:?}", current.name, target.name);
        self.client.select(target)?;
        let mut now = self.client.selected_game()?;
        if now.id != target.id {
            log::debug!(
                "Sonar: GG has not switched to {:?} yet; retrying",
                target.name
            );
            thread::sleep(VERIFY_RETRY_DELAY);
            now = self.client.selected_game()?;
        }
        if now.id == target.id {
            Ok(())
        } else {
            log::warn!("Sonar: asked for {} but GG selected {}", target.id, now.id);
            Err(DimensionError::new(format!(
                "Sonar did not switch to \"{}\".",
                target.name
            )))
        }
    }
}

impl Dimension for Sonar {
    fn kind(&self) -> DimensionKind {
        DimensionKind::Sonar
    }

    fn engage(&mut self, profile: &Profile) -> Result<DimensionState, DimensionError> {
        let Some(name) = profile.sonar_preset.as_deref() else {
            return Err(DimensionError::new(format!(
                "{} has no Sonar preset.",
                profile.name
            )));
        };
        let target = self.resolve(name)?;
        let current = self.selected()?;
        if self.prior.is_none() {
            log::debug!("Sonar: remembering {:?} to restore", current.name);
            self.prior = Some(current.clone());
        }
        self.switch_to(&target, &current)?;
        Ok(DimensionState::new(target.name).engaged(true))
    }

    fn holds_engage(&self) -> bool {
        self.prior.is_some()
    }

    fn release(&mut self, desktop: &Profile) -> Result<DimensionState, DimensionError> {
        // Latch only undoes what it did: with nothing engaged, leave the
        // preset the user picked, and skip the large `/configs` fetch.
        let Some(prior) = self.prior.clone() else {
            return Ok(DimensionState::new(self.selected()?.name));
        };
        let target = match desktop.sonar_preset.as_deref() {
            Some(name) => self.resolve(name)?,
            None => prior,
        };
        let current = self.selected()?;
        self.switch_to(&target, &current)?;
        // Forget only after a restore, so a failed release can run again.
        self.prior = None;
        Ok(DimensionState::new(target.name))
    }

    fn current_state(&mut self) -> Result<DimensionState, DimensionError> {
        let current = self.selected()?;
        Ok(DimensionState::new(current.name).engaged(self.prior.is_some()))
    }
}
