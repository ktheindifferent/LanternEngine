use super::*;
use crate::{Camera3D, FirstPersonController};

const DEFAULT_RECENT_EVENT_LIMIT: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct WorldTransitionState {
    pub id: String,
    pub kind: WorldTransitionKind,
    pub elapsed: f32,
    pub duration: f32,
}

impl WorldTransitionState {
    pub fn new(transition: &WorldTransition) -> Self {
        Self {
            id: transition.id.clone(),
            kind: transition.kind,
            elapsed: 0.0,
            duration: transition.duration.max(0.0),
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
    }

    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    pub fn alpha(&self) -> f32 {
        match self.kind {
            WorldTransitionKind::Fade => {
                let progress = self.progress();
                (1.0 - (progress * 2.0 - 1.0).abs()).clamp(0.0, 1.0)
            }
        }
    }

    pub fn finished(&self) -> bool {
        self.elapsed >= self.duration
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldFlowEvent {
    pub source: String,
    pub command: WorldCommand,
}

#[derive(Clone, Debug, PartialEq)]
struct ActiveWorldSequence {
    id: String,
    elapsed: f32,
    next_step: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldFlow {
    active_camera_profile: Option<String>,
    active_controller_profile: Option<String>,
    pending_player_spawn: Option<String>,
    transition: Option<WorldTransitionState>,
    active_sequences: Vec<ActiveWorldSequence>,
    recent_events: Vec<WorldEvent>,
    recent_event_limit: usize,
}

impl Default for WorldFlow {
    fn default() -> Self {
        Self {
            active_camera_profile: None,
            active_controller_profile: None,
            pending_player_spawn: None,
            transition: None,
            active_sequences: Vec::new(),
            recent_events: Vec::new(),
            recent_event_limit: DEFAULT_RECENT_EVENT_LIMIT,
        }
    }
}

impl WorldFlow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_profiles(
        camera_profile: impl Into<String>,
        controller_profile: impl Into<String>,
    ) -> Self {
        let mut flow = Self::new();
        flow.active_camera_profile = Some(camera_profile.into());
        flow.active_controller_profile = Some(controller_profile.into());
        flow
    }

    pub fn active_camera_profile(&self) -> Option<&str> {
        self.active_camera_profile.as_deref()
    }

    pub fn active_controller_profile(&self) -> Option<&str> {
        self.active_controller_profile.as_deref()
    }

    pub fn transition(&self) -> Option<&WorldTransitionState> {
        self.transition.as_ref()
    }

    pub fn active_sequences(&self) -> impl Iterator<Item = &str> {
        self.active_sequences
            .iter()
            .map(|sequence| sequence.id.as_str())
    }

    pub fn recent_events(&self) -> &[WorldEvent] {
        &self.recent_events
    }

    pub fn clear_recent_events(&mut self) {
        self.recent_events.clear();
    }

    pub fn set_camera_profile(
        &mut self,
        world: &World3D,
        id: impl Into<String>,
    ) -> Result<(), String> {
        let id = id.into();
        if world.camera_profile(&id).is_none() {
            return Err(format!("missing camera profile '{id}'"));
        }
        self.active_camera_profile = Some(id);
        Ok(())
    }

    pub fn set_controller_profile(
        &mut self,
        world: &World3D,
        id: impl Into<String>,
    ) -> Result<(), String> {
        let id = id.into();
        if world.controller_profile(&id).is_none() {
            return Err(format!("missing controller profile '{id}'"));
        }
        self.active_controller_profile = Some(id);
        Ok(())
    }

    pub fn camera(&self, world: &World3D) -> Result<Option<Camera3D>, String> {
        self.active_camera_profile
            .as_deref()
            .map(|id| world.camera_for_profile(id))
            .transpose()
    }

    pub fn controller_config(&self, world: &World3D) -> Option<WorldControllerConfig> {
        self.active_controller_profile
            .as_deref()
            .and_then(|id| world.controller_profile(id))
            .map(|profile| profile.config)
    }

    pub fn first_person_controller(&self, world: &World3D) -> Option<FirstPersonController> {
        self.active_controller_profile
            .as_deref()
            .and_then(|id| world.controller_profile(id))
            .map(WorldControllerProfile::first_person_controller)
    }

    pub fn start_transition(
        &mut self,
        world: &World3D,
        id: impl Into<String>,
    ) -> Result<(), String> {
        let id = id.into();
        let transition = world
            .transition(&id)
            .ok_or_else(|| format!("missing transition '{id}'"))?;
        self.transition = Some(WorldTransitionState::new(transition));
        Ok(())
    }

    pub fn update_transition(&mut self, dt: f32) {
        if let Some(transition) = &mut self.transition {
            transition.update(dt);
        }
    }

    pub fn transition_alpha(&self) -> f32 {
        self.transition
            .as_ref()
            .map_or(0.0, WorldTransitionState::alpha)
    }

    pub fn clear_finished_transition(&mut self) {
        if self
            .transition
            .as_ref()
            .is_some_and(WorldTransitionState::finished)
        {
            self.transition = None;
        }
    }

    pub fn run_sequence(&mut self, world: &World3D, id: impl Into<String>) -> Result<(), String> {
        let id = id.into();
        if world.sequence(&id).is_none() {
            return Err(format!("missing sequence '{id}'"));
        }
        self.active_sequences.retain(|sequence| sequence.id != id);
        self.active_sequences.push(ActiveWorldSequence {
            id,
            elapsed: 0.0,
            next_step: 0,
        });
        Ok(())
    }

    pub fn update_sequences(
        &mut self,
        world: &World3D,
        dt: f32,
    ) -> Result<Vec<WorldEvent>, String> {
        let mut events = Vec::new();
        for active in &mut self.active_sequences {
            active.elapsed += dt.max(0.0);
            let sequence = world
                .sequence(&active.id)
                .ok_or_else(|| format!("missing sequence '{}'", active.id))?;
            while let Some(step) = sequence.steps.get(active.next_step) {
                if step.time > active.elapsed {
                    break;
                }
                events.push(WorldEvent {
                    kind: WorldEventKind::SequenceFired,
                    source: sequence.id.clone(),
                    command: step.command.clone(),
                });
                active.next_step += 1;
            }
        }
        self.active_sequences.retain(|active| {
            world
                .sequence(&active.id)
                .is_some_and(|sequence| active.next_step < sequence.steps.len())
        });
        Ok(events)
    }

    pub fn move_player_to_spawn(
        &mut self,
        world: &World3D,
        spawn: impl Into<String>,
    ) -> Result<(), String> {
        let spawn = spawn.into();
        if world.spawn(&spawn).is_none() {
            return Err(format!("missing spawn '{spawn}'"));
        }
        self.pending_player_spawn = Some(spawn);
        Ok(())
    }

    pub fn take_player_spawn(&mut self) -> Option<String> {
        self.pending_player_spawn.take()
    }

    pub fn apply_event(
        &mut self,
        world: &World3D,
        event: &WorldEvent,
    ) -> Result<Option<WorldFlowEvent>, String> {
        self.remember_event(event);
        let applied = match &event.command {
            WorldCommand::SetCameraProfile { id } => {
                self.set_camera_profile(world, id.clone())?;
                true
            }
            WorldCommand::SetControllerProfile { id } => {
                self.set_controller_profile(world, id.clone())?;
                true
            }
            WorldCommand::StartTransition { id } => {
                self.start_transition(world, id.clone())?;
                true
            }
            WorldCommand::RunSequence { id } => {
                self.run_sequence(world, id.clone())?;
                true
            }
            WorldCommand::MovePlayerToSpawn { spawn } => {
                self.move_player_to_spawn(world, spawn.clone())?;
                true
            }
            _ => false,
        };

        Ok(applied.then(|| WorldFlowEvent {
            source: event.source.clone(),
            command: event.command.clone(),
        }))
    }

    pub fn apply_events(
        &mut self,
        world: &World3D,
        events: &[WorldEvent],
    ) -> Result<Vec<WorldFlowEvent>, String> {
        let mut flow_events = Vec::new();
        for event in events {
            if let Some(flow_event) = self.apply_event(world, event)? {
                flow_events.push(flow_event);
            }
        }
        Ok(flow_events)
    }

    fn remember_event(&mut self, event: &WorldEvent) {
        if self.recent_event_limit == 0 {
            return;
        }
        self.recent_events.push(event.clone());
        let overflow = self
            .recent_events
            .len()
            .saturating_sub(self.recent_event_limit);
        if overflow > 0 {
            self.recent_events.drain(0..overflow);
        }
    }
}
