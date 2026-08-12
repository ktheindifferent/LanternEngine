use std::{
    borrow::Borrow,
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    str::FromStr,
};

/// A stable, game-authored identifier for a loadable world level.
///
/// Level identifiers are intentionally independent from filenames. Games can
/// map them to manifests, generated worlds, network payloads, or any other
/// loader-owned representation through [`LevelDescriptor::loader_key`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LevelId(String);

impl LevelId {
    pub fn new(value: impl Into<String>) -> Result<Self, LevelIdError> {
        let value = value.into();
        if value.is_empty() {
            return Err(LevelIdError::Empty);
        }
        if value.trim() != value {
            return Err(LevelIdError::SurroundingWhitespace);
        }
        if value.chars().any(char::is_control) {
            return Err(LevelIdError::ControlCharacter);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for LevelId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for LevelId {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for LevelId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for LevelId {
    type Err = LevelIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for LevelId {
    type Error = LevelIdError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelIdError {
    Empty,
    SurroundingWhitespace,
    ControlCharacter,
}

impl fmt::Display for LevelIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "level id cannot be empty",
            Self::SurroundingWhitespace => "level id cannot have surrounding whitespace",
            Self::ControlCharacter => "level id cannot contain control characters",
        })
    }
}

impl std::error::Error for LevelIdError {}

/// Fade timings for a cross-level transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelTransitionFade {
    pub out_seconds: f32,
    pub in_seconds: f32,
}

impl LevelTransitionFade {
    pub const NONE: Self = Self {
        out_seconds: 0.0,
        in_seconds: 0.0,
    };

    pub const fn new(out_seconds: f32, in_seconds: f32) -> Self {
        Self {
            out_seconds,
            in_seconds,
        }
    }

    pub fn is_valid(self) -> bool {
        self.out_seconds.is_finite()
            && self.out_seconds >= 0.0
            && self.in_seconds.is_finite()
            && self.in_seconds >= 0.0
    }
}

impl Default for LevelTransitionFade {
    fn default() -> Self {
        Self::new(0.35, 0.35)
    }
}

/// A portal authored in one level that names a destination level and spawn.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalTransition {
    pub id: String,
    pub destination: LevelId,
    pub destination_spawn: String,
    pub fade: LevelTransitionFade,
}

impl PortalTransition {
    pub fn new(
        id: impl Into<String>,
        destination: LevelId,
        destination_spawn: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            destination,
            destination_spawn: destination_spawn.into(),
            fade: LevelTransitionFade::default(),
        }
    }

    pub fn with_fade(mut self, fade: LevelTransitionFade) -> Self {
        self.fade = fade;
        self
    }
}

/// Loader-facing metadata for one independently loadable level.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelDescriptor {
    pub id: LevelId,
    /// Opaque data understood by the host loader; it is not assumed to be a
    /// filesystem path.
    pub loader_key: String,
    pub spawns: Vec<String>,
    pub default_spawn: String,
    pub portals: Vec<PortalTransition>,
}

impl LevelDescriptor {
    pub fn new(
        id: LevelId,
        loader_key: impl Into<String>,
        default_spawn: impl Into<String>,
    ) -> Self {
        let default_spawn = default_spawn.into();
        Self {
            id,
            loader_key: loader_key.into(),
            spawns: vec![default_spawn.clone()],
            default_spawn,
            portals: Vec::new(),
        }
    }

    pub fn with_spawn(mut self, spawn: impl Into<String>) -> Self {
        self.spawns.push(spawn.into());
        self
    }

    pub fn with_portal(mut self, portal: PortalTransition) -> Self {
        self.portals.push(portal);
        self
    }

    pub fn has_spawn(&self, spawn: &str) -> bool {
        self.spawns.iter().any(|candidate| candidate == spawn)
    }

    pub fn portal(&self, id: &str) -> Option<&PortalTransition> {
        self.portals.iter().find(|portal| portal.id == id)
    }
}

/// One actionable catalog validation diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelValidationIssue {
    pub level: Option<LevelId>,
    pub portal: Option<String>,
    pub message: String,
}

impl fmt::Display for LevelValidationIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.level, &self.portal) {
            (Some(level), Some(portal)) => {
                write!(
                    formatter,
                    "level '{level}' portal '{portal}': {}",
                    self.message
                )
            }
            (Some(level), None) => write!(formatter, "level '{level}': {}", self.message),
            (None, _) => formatter.write_str(&self.message),
        }
    }
}

/// A validated collection of level descriptors and their cross-level links.
#[derive(Clone, Debug)]
pub struct LevelCatalog {
    levels: Vec<LevelDescriptor>,
    index_by_id: HashMap<LevelId, usize>,
}

impl LevelCatalog {
    pub fn new(levels: Vec<LevelDescriptor>) -> Result<Self, Vec<LevelValidationIssue>> {
        let issues = Self::validate(&levels);
        if !issues.is_empty() {
            return Err(issues);
        }

        let index_by_id = levels
            .iter()
            .enumerate()
            .map(|(index, level)| (level.id.clone(), index))
            .collect();
        Ok(Self {
            levels,
            index_by_id,
        })
    }

    pub fn validate(levels: &[LevelDescriptor]) -> Vec<LevelValidationIssue> {
        let mut issues = Vec::new();
        let mut level_ids = HashSet::new();
        for level in levels {
            if !level_ids.insert(level.id.clone()) {
                issues.push(issue(
                    Some(&level.id),
                    None,
                    format!("duplicate level id '{}'", level.id),
                ));
            }
        }

        let first_by_id: HashMap<_, _> = levels
            .iter()
            .map(|level| (level.id.clone(), level))
            .collect();
        for level in levels {
            if !valid_authored_name(&level.loader_key) {
                issues.push(issue(
                    Some(&level.id),
                    None,
                    "loader key must be non-empty, trimmed, and free of control characters",
                ));
            }

            let mut spawn_ids = HashSet::new();
            for spawn in &level.spawns {
                if !valid_authored_name(spawn) {
                    issues.push(issue(
                        Some(&level.id),
                        None,
                        "spawn ids must be non-empty, trimmed, and free of control characters",
                    ));
                } else if !spawn_ids.insert(spawn.as_str()) {
                    issues.push(issue(
                        Some(&level.id),
                        None,
                        format!("duplicate spawn id '{spawn}'"),
                    ));
                }
            }
            if !level.has_spawn(&level.default_spawn) {
                issues.push(issue(
                    Some(&level.id),
                    None,
                    format!("default spawn '{}' is not declared", level.default_spawn),
                ));
            }

            let mut portal_ids = HashSet::new();
            for portal in &level.portals {
                let diagnostic_portal = if portal.id.is_empty() {
                    "<empty>"
                } else {
                    &portal.id
                };
                if !valid_authored_name(&portal.id) {
                    issues.push(issue(
                        Some(&level.id),
                        Some(diagnostic_portal),
                        "portal id must be non-empty, trimmed, and free of control characters",
                    ));
                } else if !portal_ids.insert(portal.id.as_str()) {
                    issues.push(issue(
                        Some(&level.id),
                        Some(&portal.id),
                        "duplicate portal id",
                    ));
                }
                if !portal.fade.is_valid() {
                    issues.push(issue(
                        Some(&level.id),
                        Some(diagnostic_portal),
                        "fade durations must be finite and non-negative",
                    ));
                }
                if !valid_authored_name(&portal.destination_spawn) {
                    issues.push(issue(
                        Some(&level.id),
                        Some(diagnostic_portal),
                        "destination spawn must be non-empty, trimmed, and free of control characters",
                    ));
                }

                match first_by_id.get(&portal.destination) {
                    Some(destination) => {
                        if !destination.has_spawn(&portal.destination_spawn) {
                            issues.push(issue(
                                Some(&level.id),
                                Some(diagnostic_portal),
                                format!(
                                    "destination level '{}' has no spawn '{}'",
                                    portal.destination, portal.destination_spawn
                                ),
                            ));
                        }
                    }
                    None => issues.push(issue(
                        Some(&level.id),
                        Some(diagnostic_portal),
                        format!("destination level '{}' is not declared", portal.destination),
                    )),
                }
            }
        }
        issues
    }

    pub fn levels(&self) -> &[LevelDescriptor] {
        &self.levels
    }

    pub fn level(&self, id: &LevelId) -> Option<&LevelDescriptor> {
        self.index_by_id
            .get(id)
            .and_then(|index| self.levels.get(*index))
    }

    pub fn level_named(&self, id: &str) -> Option<&LevelDescriptor> {
        self.index_by_id
            .get(id)
            .and_then(|index| self.levels.get(*index))
    }

    pub fn portal(&self, source: &LevelId, portal: &str) -> Option<&PortalTransition> {
        self.level(source).and_then(|level| level.portal(portal))
    }
}

fn issue(
    level: Option<&LevelId>,
    portal: Option<&str>,
    message: impl Into<String>,
) -> LevelValidationIssue {
    LevelValidationIssue {
        level: level.cloned(),
        portal: portal.map(str::to_owned),
        message: message.into(),
    }
}

fn valid_authored_name(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

/// Correlates queued commands and acknowledgements for one transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LevelTransitionTicket(u64);

impl LevelTransitionTicket {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Destination spawn data passed atomically with a level swap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnHandoff {
    pub source_level: Option<LevelId>,
    pub source_portal: Option<String>,
    pub destination_level: LevelId,
    pub destination_spawn: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelLoadCommand {
    pub ticket: LevelTransitionTicket,
    pub level: LevelId,
    /// Opaque loader-owned data copied from the destination descriptor.
    pub loader_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelSwapCommand {
    pub ticket: LevelTransitionTicket,
    pub handoff: SpawnHandoff,
}

/// Commands emitted by [`LevelSession`] for the host's loader and scene owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelSessionCommand {
    Load(LevelLoadCommand),
    Swap(LevelSwapCommand),
}

impl LevelSessionCommand {
    pub fn ticket(&self) -> LevelTransitionTicket {
        match self {
            Self::Load(command) => command.ticket,
            Self::Swap(command) => command.ticket,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelTransitionPhase {
    FadingOut,
    AwaitingLoad,
    AwaitingSwap,
    FadingIn,
    /// A failed load or swap is fading back to the unchanged source level.
    Recovering,
}

/// Read-only presentation state for an active cross-level transition.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelTransitionState {
    ticket: LevelTransitionTicket,
    handoff: SpawnHandoff,
    fade: LevelTransitionFade,
    phase: LevelTransitionPhase,
    phase_elapsed: f32,
    load_progress: f32,
}

impl LevelTransitionState {
    pub fn ticket(&self) -> LevelTransitionTicket {
        self.ticket
    }

    pub fn handoff(&self) -> &SpawnHandoff {
        &self.handoff
    }

    pub fn fade(&self) -> LevelTransitionFade {
        self.fade
    }

    pub fn phase(&self) -> LevelTransitionPhase {
        self.phase
    }

    pub fn load_progress(&self) -> f32 {
        self.load_progress
    }

    /// Progress within the current phase, clamped to `0.0..=1.0`.
    pub fn phase_progress(&self) -> f32 {
        match self.phase {
            LevelTransitionPhase::FadingOut => progress(self.phase_elapsed, self.fade.out_seconds),
            LevelTransitionPhase::AwaitingLoad => self.load_progress,
            LevelTransitionPhase::AwaitingSwap => 1.0,
            LevelTransitionPhase::FadingIn | LevelTransitionPhase::Recovering => {
                progress(self.phase_elapsed, self.fade.in_seconds)
            }
        }
    }

    /// Coarse whole-transition progress suitable for a loading indicator.
    pub fn progress(&self) -> f32 {
        match self.phase {
            LevelTransitionPhase::FadingOut => self.phase_progress() * 0.2,
            LevelTransitionPhase::AwaitingLoad => 0.2 + self.load_progress * 0.5,
            LevelTransitionPhase::AwaitingSwap => 0.7,
            LevelTransitionPhase::FadingIn => 0.7 + self.phase_progress() * 0.3,
            LevelTransitionPhase::Recovering => self.phase_progress(),
        }
        .clamp(0.0, 1.0)
    }

    /// Full-screen fade opacity. Load and swap acknowledgements happen while
    /// this is `1.0`, preventing a partially constructed level from showing.
    pub fn fade_alpha(&self) -> f32 {
        match self.phase {
            LevelTransitionPhase::FadingOut => self.phase_progress(),
            LevelTransitionPhase::AwaitingLoad | LevelTransitionPhase::AwaitingSwap => 1.0,
            LevelTransitionPhase::FadingIn | LevelTransitionPhase::Recovering => {
                1.0 - self.phase_progress()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelTransitionFailure {
    pub ticket: LevelTransitionTicket,
    pub destination: LevelId,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelSessionError {
    NoActiveLevel,
    UnknownLevel(LevelId),
    UnknownPortal {
        level: LevelId,
        portal: String,
    },
    UnknownSpawn {
        level: LevelId,
        spawn: String,
    },
    TransitionInProgress(LevelTransitionTicket),
    NoTransition,
    StaleTicket {
        expected: LevelTransitionTicket,
        received: LevelTransitionTicket,
    },
    WrongPhase {
        expected: LevelTransitionPhase,
        actual: LevelTransitionPhase,
    },
    InvalidFade,
    InvalidLoadProgress,
    CannotFailInPhase(LevelTransitionPhase),
}

impl fmt::Display for LevelSessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveLevel => formatter.write_str("no active level"),
            Self::UnknownLevel(level) => write!(formatter, "unknown level '{level}'"),
            Self::UnknownPortal { level, portal } => {
                write!(formatter, "level '{level}' has no portal '{portal}'")
            }
            Self::UnknownSpawn { level, spawn } => {
                write!(formatter, "level '{level}' has no spawn '{spawn}'")
            }
            Self::TransitionInProgress(ticket) => {
                write!(
                    formatter,
                    "level transition {} is already active",
                    ticket.get()
                )
            }
            Self::NoTransition => formatter.write_str("no level transition is active"),
            Self::StaleTicket { expected, received } => write!(
                formatter,
                "stale level transition ticket {} (expected {})",
                received.get(),
                expected.get()
            ),
            Self::WrongPhase { expected, actual } => write!(
                formatter,
                "level transition is in phase {actual:?}, expected {expected:?}"
            ),
            Self::InvalidFade => {
                formatter.write_str("fade durations must be finite and non-negative")
            }
            Self::InvalidLoadProgress => {
                formatter.write_str("load progress must be a finite number")
            }
            Self::CannotFailInPhase(phase) => {
                write!(
                    formatter,
                    "cannot fail a level transition in phase {phase:?}"
                )
            }
        }
    }
}

impl std::error::Error for LevelSessionError {}

/// Owns one active level and coordinates host-driven loading and swapping.
///
/// The session never reads files and never owns loaded level payloads. The
/// host drains [`LevelSessionCommand`] values, invokes its loader/scene
/// callbacks, and acknowledges success with [`Self::confirm_loaded`] and
/// [`Self::confirm_swapped`].
#[derive(Clone, Debug)]
pub struct LevelSession {
    catalog: LevelCatalog,
    active_level: Option<LevelId>,
    transition: Option<LevelTransitionState>,
    commands: VecDeque<LevelSessionCommand>,
    next_ticket: u64,
    last_failure: Option<LevelTransitionFailure>,
}

impl LevelSession {
    pub fn new(catalog: LevelCatalog) -> Self {
        Self {
            catalog,
            active_level: None,
            transition: None,
            commands: VecDeque::new(),
            next_ticket: 1,
            last_failure: None,
        }
    }

    /// Creates a session for a level the host has already loaded and made
    /// active, avoiding a synthetic boot transition.
    pub fn with_active_level(
        catalog: LevelCatalog,
        active_level: LevelId,
    ) -> Result<Self, LevelSessionError> {
        if catalog.level(&active_level).is_none() {
            return Err(LevelSessionError::UnknownLevel(active_level));
        }
        let mut session = Self::new(catalog);
        session.active_level = Some(active_level);
        Ok(session)
    }

    pub fn catalog(&self) -> &LevelCatalog {
        &self.catalog
    }

    pub fn active_level(&self) -> Option<&LevelId> {
        self.active_level.as_ref()
    }

    pub fn active_descriptor(&self) -> Option<&LevelDescriptor> {
        self.active_level
            .as_ref()
            .and_then(|level| self.catalog.level(level))
    }

    pub fn transition(&self) -> Option<&LevelTransitionState> {
        self.transition.as_ref()
    }

    pub fn transition_progress(&self) -> f32 {
        self.transition
            .as_ref()
            .map_or(1.0, LevelTransitionState::progress)
    }

    pub fn fade_alpha(&self) -> f32 {
        self.transition
            .as_ref()
            .map_or(0.0, LevelTransitionState::fade_alpha)
    }

    pub fn pending_commands(
        &self,
    ) -> impl ExactSizeIterator<Item = &LevelSessionCommand> + DoubleEndedIterator {
        self.commands.iter()
    }

    pub fn take_command(&mut self) -> Option<LevelSessionCommand> {
        self.commands.pop_front()
    }

    /// Requests the portal authored in the currently active level.
    pub fn request_portal(
        &mut self,
        portal_id: &str,
    ) -> Result<LevelTransitionTicket, LevelSessionError> {
        let source = self
            .active_level
            .clone()
            .ok_or(LevelSessionError::NoActiveLevel)?;
        let portal = self
            .catalog
            .portal(&source, portal_id)
            .cloned()
            .ok_or_else(|| LevelSessionError::UnknownPortal {
                level: source,
                portal: portal_id.to_owned(),
            })?;
        self.begin_transition(
            portal.destination,
            portal.destination_spawn,
            portal.fade,
            Some(portal.id),
        )
    }

    /// Requests a destination directly. Omitting `destination_spawn` selects
    /// the descriptor's default spawn. This also drives the initial load when
    /// the session has no active level.
    pub fn request_level(
        &mut self,
        destination: &LevelId,
        destination_spawn: Option<&str>,
        fade: LevelTransitionFade,
    ) -> Result<LevelTransitionTicket, LevelSessionError> {
        let descriptor = self
            .catalog
            .level(destination)
            .ok_or_else(|| LevelSessionError::UnknownLevel(destination.clone()))?;
        let spawn = destination_spawn.unwrap_or(&descriptor.default_spawn);
        if !descriptor.has_spawn(spawn) {
            return Err(LevelSessionError::UnknownSpawn {
                level: destination.clone(),
                spawn: spawn.to_owned(),
            });
        }
        if !fade.is_valid() {
            return Err(LevelSessionError::InvalidFade);
        }
        self.begin_transition(destination.clone(), spawn.to_owned(), fade, None)
    }

    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }

        let phase = match self.transition.as_ref() {
            Some(transition) => transition.phase,
            None => return,
        };
        match phase {
            LevelTransitionPhase::FadingOut => {
                let finished = {
                    let transition = self.transition.as_mut().expect("transition checked above");
                    transition.phase_elapsed =
                        (transition.phase_elapsed + dt).min(transition.fade.out_seconds);
                    transition.phase_progress() >= 1.0
                };
                if finished {
                    self.queue_load();
                }
            }
            LevelTransitionPhase::FadingIn | LevelTransitionPhase::Recovering => {
                let finished = {
                    let transition = self.transition.as_mut().expect("transition checked above");
                    transition.phase_elapsed =
                        (transition.phase_elapsed + dt).min(transition.fade.in_seconds);
                    transition.phase_progress() >= 1.0
                };
                if finished {
                    self.transition = None;
                }
            }
            LevelTransitionPhase::AwaitingLoad | LevelTransitionPhase::AwaitingSwap => {}
        }
    }

    /// Reports asynchronous loader progress. Values outside the unit interval
    /// are clamped; non-finite values are rejected.
    pub fn report_load_progress(
        &mut self,
        ticket: LevelTransitionTicket,
        progress: f32,
    ) -> Result<(), LevelSessionError> {
        if !progress.is_finite() {
            return Err(LevelSessionError::InvalidLoadProgress);
        }
        let transition = self.transition_for_ticket_mut(ticket)?;
        require_phase(transition, LevelTransitionPhase::AwaitingLoad)?;
        transition.load_progress = progress.clamp(0.0, 1.0);
        Ok(())
    }

    /// Acknowledges that the host loader has prepared the destination and
    /// queues the atomic swap command.
    pub fn confirm_loaded(
        &mut self,
        ticket: LevelTransitionTicket,
    ) -> Result<(), LevelSessionError> {
        let transition = self.transition_for_ticket_mut(ticket)?;
        require_phase(transition, LevelTransitionPhase::AwaitingLoad)?;
        transition.load_progress = 1.0;
        transition.phase = LevelTransitionPhase::AwaitingSwap;
        transition.phase_elapsed = 0.0;
        let handoff = transition.handoff.clone();

        self.remove_queued(ticket);
        self.commands
            .push_back(LevelSessionCommand::Swap(LevelSwapCommand {
                ticket,
                handoff,
            }));
        Ok(())
    }

    /// Acknowledges that the host has installed the destination level. The
    /// returned handoff can be applied to a player/controller owned elsewhere.
    pub fn confirm_swapped(
        &mut self,
        ticket: LevelTransitionTicket,
    ) -> Result<SpawnHandoff, LevelSessionError> {
        let transition = self.transition_for_ticket_mut(ticket)?;
        require_phase(transition, LevelTransitionPhase::AwaitingSwap)?;
        let handoff = transition.handoff.clone();
        let fade_in = transition.fade.in_seconds;

        self.active_level = Some(handoff.destination_level.clone());
        self.remove_queued(ticket);
        if fade_in <= f32::EPSILON {
            self.transition = None;
        } else if let Some(transition) = &mut self.transition {
            transition.phase = LevelTransitionPhase::FadingIn;
            transition.phase_elapsed = 0.0;
        }
        Ok(handoff)
    }

    /// Cancels a failed request and fades back to the unchanged source level.
    pub fn fail_transition(
        &mut self,
        ticket: LevelTransitionTicket,
        message: impl Into<String>,
    ) -> Result<(), LevelSessionError> {
        let transition = self.transition_for_ticket_mut(ticket)?;
        if matches!(
            transition.phase,
            LevelTransitionPhase::FadingIn | LevelTransitionPhase::Recovering
        ) {
            return Err(LevelSessionError::CannotFailInPhase(transition.phase));
        }
        let current_alpha = transition.fade_alpha();
        let destination = transition.handoff.destination_level.clone();
        let can_recover = transition.handoff.source_level.is_some()
            && current_alpha > 0.0
            && transition.fade.in_seconds > f32::EPSILON;
        if can_recover {
            transition.phase = LevelTransitionPhase::Recovering;
            transition.phase_elapsed = (1.0 - current_alpha) * transition.fade.in_seconds;
        }

        self.remove_queued(ticket);
        self.last_failure = Some(LevelTransitionFailure {
            ticket,
            destination,
            message: message.into(),
        });
        if !can_recover {
            self.transition = None;
        }
        Ok(())
    }

    pub fn take_last_failure(&mut self) -> Option<LevelTransitionFailure> {
        self.last_failure.take()
    }

    fn begin_transition(
        &mut self,
        destination: LevelId,
        destination_spawn: String,
        fade: LevelTransitionFade,
        source_portal: Option<String>,
    ) -> Result<LevelTransitionTicket, LevelSessionError> {
        if let Some(transition) = &self.transition {
            return Err(LevelSessionError::TransitionInProgress(transition.ticket));
        }

        let ticket = LevelTransitionTicket(self.next_ticket);
        self.next_ticket = self.next_ticket.wrapping_add(1).max(1);
        let should_fade_out = self.active_level.is_some() && fade.out_seconds > f32::EPSILON;
        self.transition = Some(LevelTransitionState {
            ticket,
            handoff: SpawnHandoff {
                source_level: self.active_level.clone(),
                source_portal,
                destination_level: destination,
                destination_spawn,
            },
            fade,
            phase: if should_fade_out {
                LevelTransitionPhase::FadingOut
            } else {
                LevelTransitionPhase::AwaitingLoad
            },
            phase_elapsed: 0.0,
            load_progress: 0.0,
        });
        if !should_fade_out {
            self.queue_load();
        }
        Ok(ticket)
    }

    fn queue_load(&mut self) {
        let Some(transition) = &mut self.transition else {
            return;
        };
        transition.phase = LevelTransitionPhase::AwaitingLoad;
        transition.phase_elapsed = 0.0;
        let descriptor = self
            .catalog
            .level(&transition.handoff.destination_level)
            .expect("validated session destination");
        self.commands
            .push_back(LevelSessionCommand::Load(LevelLoadCommand {
                ticket: transition.ticket,
                level: descriptor.id.clone(),
                loader_key: descriptor.loader_key.clone(),
            }));
    }

    fn transition_for_ticket_mut(
        &mut self,
        ticket: LevelTransitionTicket,
    ) -> Result<&mut LevelTransitionState, LevelSessionError> {
        let transition = self
            .transition
            .as_mut()
            .ok_or(LevelSessionError::NoTransition)?;
        if transition.ticket != ticket {
            return Err(LevelSessionError::StaleTicket {
                expected: transition.ticket,
                received: ticket,
            });
        }
        Ok(transition)
    }

    fn remove_queued(&mut self, ticket: LevelTransitionTicket) {
        self.commands.retain(|command| command.ticket() != ticket);
    }
}

fn require_phase(
    transition: &LevelTransitionState,
    expected: LevelTransitionPhase,
) -> Result<(), LevelSessionError> {
    if transition.phase == expected {
        Ok(())
    } else {
        Err(LevelSessionError::WrongPhase {
            expected,
            actual: transition.phase,
        })
    }
}

fn progress(elapsed: f32, duration: f32) -> f32 {
    if duration <= f32::EPSILON {
        1.0
    } else {
        (elapsed / duration).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> LevelId {
        LevelId::new(value).unwrap()
    }

    fn catalog() -> LevelCatalog {
        let cabin = LevelDescriptor::new(id("cabin"), "world:cabin", "door")
            .with_spawn("bed")
            .with_portal(
                PortalTransition::new("front_door", id("town"), "cabin_steps")
                    .with_fade(LevelTransitionFade::new(0.4, 0.6)),
            );
        let town = LevelDescriptor::new(id("town"), "world:town", "road")
            .with_spawn("cabin_steps")
            .with_portal(
                PortalTransition::new("enter_cabin", id("cabin"), "door")
                    .with_fade(LevelTransitionFade::new(0.4, 0.6)),
            );
        LevelCatalog::new(vec![town, cabin]).unwrap()
    }

    #[test]
    fn level_ids_reject_ambiguous_authored_values() {
        assert_eq!(LevelId::new(""), Err(LevelIdError::Empty));
        assert_eq!(
            LevelId::new(" town"),
            Err(LevelIdError::SurroundingWhitespace)
        );
        assert_eq!(
            LevelId::new("town\n"),
            Err(LevelIdError::SurroundingWhitespace)
        );
        assert_eq!(id("old_hollow").as_str(), "old_hollow");
    }

    #[test]
    fn catalog_validation_reports_local_and_cross_level_errors() {
        let broken_portal = PortalTransition::new("door", id("missing"), "nowhere")
            .with_fade(LevelTransitionFade::new(f32::NAN, -1.0));
        let first = LevelDescriptor {
            id: id("town"),
            loader_key: " ".to_owned(),
            spawns: vec!["road".to_owned(), "road".to_owned()],
            default_spawn: "missing_default".to_owned(),
            portals: vec![broken_portal.clone(), broken_portal],
        };
        let duplicate = LevelDescriptor::new(id("town"), "world:town-copy", "road");

        let issues = LevelCatalog::new(vec![first, duplicate]).unwrap_err();
        let messages: Vec<_> = issues.iter().map(ToString::to_string).collect();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("duplicate level"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("loader key"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("duplicate spawn"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("default spawn"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("duplicate portal"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("fade durations"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("is not declared"))
        );
    }

    #[test]
    fn portal_transition_queues_load_then_atomic_swap_and_spawn_handoff() {
        let mut session = LevelSession::with_active_level(catalog(), id("town")).unwrap();
        let ticket = session.request_portal("enter_cabin").unwrap();
        assert_eq!(
            session.transition().unwrap().phase(),
            LevelTransitionPhase::FadingOut
        );
        assert_eq!(session.fade_alpha(), 0.0);

        session.advance(0.2);
        assert!((session.fade_alpha() - 0.5).abs() < 0.0001);
        assert_eq!(session.pending_commands().len(), 0);
        session.advance(0.2);
        assert_eq!(session.fade_alpha(), 1.0);
        assert_eq!(
            session.take_command(),
            Some(LevelSessionCommand::Load(LevelLoadCommand {
                ticket,
                level: id("cabin"),
                loader_key: "world:cabin".to_owned(),
            }))
        );

        session.report_load_progress(ticket, 0.5).unwrap();
        assert_eq!(session.transition().unwrap().load_progress(), 0.5);
        session.confirm_loaded(ticket).unwrap();
        let LevelSessionCommand::Swap(swap) = session.take_command().unwrap() else {
            panic!("expected swap command");
        };
        assert_eq!(swap.ticket, ticket);
        assert_eq!(swap.handoff.source_level, Some(id("town")));
        assert_eq!(swap.handoff.source_portal.as_deref(), Some("enter_cabin"));
        assert_eq!(swap.handoff.destination_level, id("cabin"));
        assert_eq!(swap.handoff.destination_spawn, "door");

        let handoff = session.confirm_swapped(ticket).unwrap();
        assert_eq!(handoff, swap.handoff);
        assert_eq!(session.active_level(), Some(&id("cabin")));
        assert_eq!(
            session.transition().unwrap().phase(),
            LevelTransitionPhase::FadingIn
        );
        assert_eq!(session.fade_alpha(), 1.0);
        session.advance(0.3);
        assert!((session.fade_alpha() - 0.5).abs() < 0.0001);
        session.advance(0.3);
        assert!(session.transition().is_none());
        assert_eq!(session.fade_alpha(), 0.0);
    }

    #[test]
    fn a_session_without_an_active_level_queues_its_initial_load_immediately() {
        let mut session = LevelSession::new(catalog());
        let ticket = session
            .request_level(&id("town"), None, LevelTransitionFade::default())
            .unwrap();
        assert_eq!(
            session.transition().unwrap().phase(),
            LevelTransitionPhase::AwaitingLoad
        );
        assert_eq!(session.fade_alpha(), 1.0);
        let LevelSessionCommand::Load(command) = session.take_command().unwrap() else {
            panic!("expected load command");
        };
        assert_eq!(command.ticket, ticket);
        assert_eq!(command.level, id("town"));
        assert_eq!(command.loader_key, "world:town");
    }

    #[test]
    fn transition_tickets_reject_busy_requests_and_stale_acknowledgements() {
        let mut session = LevelSession::with_active_level(catalog(), id("town")).unwrap();
        let ticket = session.request_portal("enter_cabin").unwrap();
        assert_eq!(
            session.request_portal("enter_cabin"),
            Err(LevelSessionError::TransitionInProgress(ticket))
        );
        session.advance(0.4);
        let stale = LevelTransitionTicket(ticket.get() + 1);
        assert_eq!(
            session.confirm_loaded(stale),
            Err(LevelSessionError::StaleTicket {
                expected: ticket,
                received: stale,
            })
        );
        assert_eq!(
            session.confirm_swapped(ticket),
            Err(LevelSessionError::WrongPhase {
                expected: LevelTransitionPhase::AwaitingSwap,
                actual: LevelTransitionPhase::AwaitingLoad,
            })
        );
    }

    #[test]
    fn loader_failure_recovers_to_the_source_without_a_stale_command() {
        let mut session = LevelSession::with_active_level(catalog(), id("town")).unwrap();
        let ticket = session.request_portal("enter_cabin").unwrap();
        session.advance(0.4);
        assert_eq!(session.pending_commands().len(), 1);

        session
            .fail_transition(ticket, "asset unavailable")
            .unwrap();
        assert_eq!(session.pending_commands().len(), 0);
        assert_eq!(session.active_level(), Some(&id("town")));
        assert_eq!(
            session.transition().unwrap().phase(),
            LevelTransitionPhase::Recovering
        );
        assert_eq!(session.fade_alpha(), 1.0);
        session.advance(0.6);
        assert!(session.transition().is_none());
        assert_eq!(
            session.take_last_failure(),
            Some(LevelTransitionFailure {
                ticket,
                destination: id("cabin"),
                message: "asset unavailable".to_owned(),
            })
        );
    }

    #[test]
    fn progress_is_defensive_and_clamped() {
        let mut session = LevelSession::new(catalog());
        assert_eq!(
            session.request_level(
                &id("town"),
                None,
                LevelTransitionFade::new(f32::INFINITY, 0.2),
            ),
            Err(LevelSessionError::InvalidFade)
        );
        let ticket = session
            .request_level(&id("town"), None, LevelTransitionFade::default())
            .unwrap();
        session.report_load_progress(ticket, 2.0).unwrap();
        assert_eq!(session.transition().unwrap().load_progress(), 1.0);
        assert_eq!(
            session.report_load_progress(ticket, f32::NAN),
            Err(LevelSessionError::InvalidLoadProgress)
        );
        assert!(session.transition_progress().is_finite());
        session.advance(f32::NAN);
        assert_eq!(session.fade_alpha(), 1.0);
    }

    #[test]
    fn zero_duration_transition_can_complete_without_an_update_tick() {
        let mut session = LevelSession::with_active_level(catalog(), id("town")).unwrap();
        let ticket = session
            .request_level(&id("cabin"), Some("bed"), LevelTransitionFade::NONE)
            .unwrap();
        assert!(matches!(
            session.take_command(),
            Some(LevelSessionCommand::Load(_))
        ));
        session.confirm_loaded(ticket).unwrap();
        assert!(matches!(
            session.take_command(),
            Some(LevelSessionCommand::Swap(_))
        ));
        let handoff = session.confirm_swapped(ticket).unwrap();
        assert_eq!(handoff.destination_spawn, "bed");
        assert_eq!(session.active_level(), Some(&id("cabin")));
        assert!(session.transition().is_none());
    }
}
