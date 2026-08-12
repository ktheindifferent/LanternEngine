use std::collections::HashMap;
use std::error::Error;
use std::fmt::{Display, Formatter};

use crate::math::{Mat4, Vec3};
use crate::scene3d::Transform3D;

#[derive(Clone, Copy, Default)]
pub struct Timer {
    remaining: f32,
}

impl Timer {
    pub fn new(seconds: f32) -> Self {
        Self {
            remaining: seconds.max(0.0),
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.remaining = (self.remaining - dt).max(0.0);
        self.done()
    }

    pub fn reset(&mut self, seconds: f32) {
        self.remaining = seconds.max(0.0);
    }

    pub fn done(self) -> bool {
        self.remaining <= 0.0
    }

    pub fn remaining(self) -> f32 {
        self.remaining
    }

    pub fn fraction(self, duration: f32) -> f32 {
        if duration <= 0.0 {
            0.0
        } else {
            (self.remaining / duration).clamp(0.0, 1.0)
        }
    }
}

pub fn pulse(time: f32, hz: f32, low: f32, high: f32) -> f32 {
    let t = (time * hz * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    low + (high - low) * t
}

/// A rigid joint in a transform hierarchy.
///
/// Parent indices refer to earlier joints in the same [`TransformRig`]. Keeping
/// joints in parent-first order makes pose composition deterministic and
/// allocation-light enough for per-frame character animation.
#[derive(Clone, Debug, PartialEq)]
pub struct RigJoint {
    id: String,
    parent: Option<usize>,
    bind: Transform3D,
}

impl RigJoint {
    pub fn root(id: impl Into<String>, bind: Transform3D) -> Self {
        Self {
            id: id.into(),
            parent: None,
            bind,
        }
    }

    pub fn child(id: impl Into<String>, parent: usize, bind: Transform3D) -> Self {
        Self {
            id: id.into(),
            parent: Some(parent),
            bind,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn parent(&self) -> Option<usize> {
        self.parent
    }

    pub fn bind(&self) -> Transform3D {
        self.bind
    }
}

/// Validation and pose-composition errors produced by [`TransformRig`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RigError {
    EmptyJointId {
        index: usize,
    },
    DuplicateJointId {
        id: String,
    },
    InvalidParent {
        joint: String,
        joint_index: usize,
        parent: usize,
    },
    PoseSizeMismatch {
        expected: usize,
        actual: usize,
    },
}

impl Display for RigError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyJointId { index } => {
                write!(formatter, "rig joint {index} has an empty id")
            }
            Self::DuplicateJointId { id } => {
                write!(formatter, "rig contains duplicate joint id '{id}'")
            }
            Self::InvalidParent {
                joint,
                joint_index,
                parent,
            } => write!(
                formatter,
                "rig joint '{joint}' at index {joint_index} references parent {parent}, but parents must precede their children"
            ),
            Self::PoseSizeMismatch { expected, actual } => write!(
                formatter,
                "rig pose has {actual} local transforms, expected {expected}"
            ),
        }
    }
}

impl Error for RigError {}

/// A validated parent-first hierarchy for rigid character or prop parts.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformRig {
    joints: Vec<RigJoint>,
    index_by_id: HashMap<String, usize>,
}

impl TransformRig {
    pub fn new(joints: impl Into<Vec<RigJoint>>) -> Result<Self, RigError> {
        let joints = joints.into();
        let mut index_by_id = HashMap::with_capacity(joints.len());
        for (joint_index, joint) in joints.iter().enumerate() {
            if joint.id.is_empty() {
                return Err(RigError::EmptyJointId { index: joint_index });
            }
            if index_by_id.contains_key(&joint.id) {
                return Err(RigError::DuplicateJointId {
                    id: joint.id.clone(),
                });
            }
            if let Some(parent) = joint.parent
                && parent >= joint_index
            {
                return Err(RigError::InvalidParent {
                    joint: joint.id.clone(),
                    joint_index,
                    parent,
                });
            }
            index_by_id.insert(joint.id.clone(), joint_index);
        }
        Ok(Self {
            joints,
            index_by_id,
        })
    }

    pub fn joints(&self) -> &[RigJoint] {
        &self.joints
    }

    pub fn joint_index(&self, id: &str) -> Option<usize> {
        self.index_by_id.get(id).copied()
    }

    pub fn bind_pose(&self) -> TransformPose {
        TransformPose::new(self.joints.iter().map(RigJoint::bind).collect::<Vec<_>>())
    }

    /// Composes local pose transforms into model-space matrices beneath
    /// `root`. Multiple root joints are supported and each receives the same
    /// external root matrix.
    pub fn model_matrices(&self, pose: &TransformPose, root: Mat4) -> Result<Vec<Mat4>, RigError> {
        self.require_pose_size(pose)?;
        let mut matrices = Vec::with_capacity(self.joints.len());
        for (joint, local) in self.joints.iter().zip(pose.locals.iter()) {
            let local = local.matrix();
            let model = joint
                .parent
                .map_or(root * local, |parent| matrices[parent] * local);
            matrices.push(model);
        }
        Ok(matrices)
    }

    fn require_pose_size(&self, pose: &TransformPose) -> Result<(), RigError> {
        if pose.locals.len() == self.joints.len() {
            Ok(())
        } else {
            Err(RigError::PoseSizeMismatch {
                expected: self.joints.len(),
                actual: pose.locals.len(),
            })
        }
    }
}

/// Local transforms for every joint in a [`TransformRig`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransformPose {
    locals: Vec<Transform3D>,
}

impl TransformPose {
    pub fn new(locals: impl Into<Vec<Transform3D>>) -> Self {
        Self {
            locals: locals.into(),
        }
    }

    pub fn len(&self) -> usize {
        self.locals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.locals.is_empty()
    }

    pub fn locals(&self) -> &[Transform3D] {
        &self.locals
    }

    pub fn local(&self, joint: usize) -> Option<Transform3D> {
        self.locals.get(joint).copied()
    }

    pub fn local_mut(&mut self, joint: usize) -> Option<&mut Transform3D> {
        self.locals.get_mut(joint)
    }

    pub fn blended(&self, target: &Self, amount: f32) -> Result<Self, RigError> {
        self.require_matching_pose(target)?;
        Ok(Self::new(
            self.locals
                .iter()
                .copied()
                .zip(target.locals.iter().copied())
                .map(|(from, to)| blend_transform(from, to, amount))
                .collect::<Vec<_>>(),
        ))
    }

    /// Smoothly approaches `target` using an exponential response measured per
    /// second. This gives nearly identical results when a frame is split into
    /// several smaller time steps.
    pub fn smooth_towards(
        &mut self,
        target: &Self,
        response: f32,
        dt: f32,
    ) -> Result<(), RigError> {
        self.require_matching_pose(target)?;
        let amount = animation_smoothing(response, dt);
        for (local, target) in self.locals.iter_mut().zip(target.locals.iter().copied()) {
            *local = blend_transform(*local, target, amount);
        }
        Ok(())
    }

    fn require_matching_pose(&self, target: &Self) -> Result<(), RigError> {
        if self.locals.len() == target.locals.len() {
            Ok(())
        } else {
            Err(RigError::PoseSizeMismatch {
                expected: self.locals.len(),
                actual: target.locals.len(),
            })
        }
    }
}

/// Interpolates a local transform, taking the shortest path around each Euler
/// rotation axis.
pub fn blend_transform(from: Transform3D, to: Transform3D, amount: f32) -> Transform3D {
    let amount = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Transform3D {
        position: lerp_vec3(from.position, to.position, amount),
        rotation: Vec3::new(
            blend_angle(from.rotation.x, to.rotation.x, amount),
            blend_angle(from.rotation.y, to.rotation.y, amount),
            blend_angle(from.rotation.z, to.rotation.z, amount),
        ),
        scale: lerp_vec3(from.scale, to.scale, amount),
    }
}

/// Returns the frame-independent blend fraction for an exponential response.
pub fn animation_smoothing(response: f32, dt: f32) -> f32 {
    if response.is_nan() || dt.is_nan() || response <= 0.0 || dt <= 0.0 {
        return 0.0;
    }
    if response.is_infinite() || dt.is_infinite() {
        return 1.0;
    }
    (1.0 - (-response * dt).exp()).clamp(0.0, 1.0)
}

fn lerp_vec3(from: Vec3, to: Vec3, amount: f32) -> Vec3 {
    from + (to - from) * amount
}

fn blend_angle(from: f32, to: f32, amount: f32) -> f32 {
    let delta =
        (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    from + delta * amount
}

#[cfg(test)]
mod tests {
    use super::{
        RigError, RigJoint, TransformPose, TransformRig, animation_smoothing, blend_transform,
    };
    use crate::{Mat4, Transform3D, Vec3};

    fn transform(position: Vec3) -> Transform3D {
        Transform3D {
            position,
            ..Transform3D::default()
        }
    }

    fn point(matrix: Mat4) -> Vec3 {
        let point = matrix.transform_point(Vec3::ZERO);
        Vec3::new(point[0], point[1], point[2])
    }

    fn assert_near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.0001,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn rig_rejects_empty_and_duplicate_joint_ids() {
        assert_eq!(
            TransformRig::new(vec![RigJoint::root("", Transform3D::default())]).unwrap_err(),
            RigError::EmptyJointId { index: 0 }
        );

        let duplicate = TransformRig::new(vec![
            RigJoint::root("body", Transform3D::default()),
            RigJoint::child("body", 0, Transform3D::default()),
        ])
        .unwrap_err();
        assert_eq!(
            duplicate,
            RigError::DuplicateJointId {
                id: "body".to_string()
            }
        );
    }

    #[test]
    fn rig_rejects_self_forward_and_out_of_range_parents() {
        let self_parent =
            TransformRig::new(vec![RigJoint::child("root", 0, Transform3D::default())])
                .unwrap_err();
        assert_eq!(
            self_parent,
            RigError::InvalidParent {
                joint: "root".to_string(),
                joint_index: 0,
                parent: 0,
            }
        );

        let forward_parent = TransformRig::new(vec![
            RigJoint::root("root", Transform3D::default()),
            RigJoint::child("hand", 2, Transform3D::default()),
            RigJoint::child("arm", 0, Transform3D::default()),
        ])
        .unwrap_err();
        assert_eq!(
            forward_parent,
            RigError::InvalidParent {
                joint: "hand".to_string(),
                joint_index: 1,
                parent: 2,
            }
        );

        let out_of_range = TransformRig::new(vec![
            RigJoint::root("root", Transform3D::default()),
            RigJoint::child("hand", 99, Transform3D::default()),
        ])
        .unwrap_err();
        assert_eq!(
            out_of_range,
            RigError::InvalidParent {
                joint: "hand".to_string(),
                joint_index: 1,
                parent: 99,
            }
        );
    }

    #[test]
    fn bind_pose_copies_joint_local_transforms() {
        let rig = TransformRig::new(vec![
            RigJoint::root("body", transform(Vec3::new(1.0, 2.0, 3.0))),
            RigJoint::child("head", 0, transform(Vec3::new(0.0, 1.0, 0.0))),
        ])
        .unwrap();
        let pose = rig.bind_pose();

        assert_eq!(pose.len(), 2);
        assert_eq!(pose.local(0), Some(rig.joints()[0].bind()));
        assert_eq!(pose.local(1), Some(rig.joints()[1].bind()));
        assert_eq!(rig.joint_index("head"), Some(1));
    }

    #[test]
    fn model_matrices_compose_parent_rotation_and_external_root() {
        let rig = TransformRig::new(vec![
            RigJoint::root(
                "body",
                Transform3D {
                    position: Vec3::new(1.0, 0.0, 0.0),
                    rotation: Vec3::new(0.0, std::f32::consts::FRAC_PI_2, 0.0),
                    ..Transform3D::default()
                },
            ),
            RigJoint::child("hand", 0, transform(Vec3::new(1.0, 0.0, 0.0))),
        ])
        .unwrap();
        let matrices = rig
            .model_matrices(
                &rig.bind_pose(),
                Mat4::translation(Vec3::new(5.0, 2.0, 0.0)),
            )
            .unwrap();

        assert_eq!(point(matrices[0]), Vec3::new(6.0, 2.0, 0.0));
        let hand = point(matrices[1]);
        assert_near(hand.x, 6.0);
        assert_near(hand.y, 2.0);
        assert_near(hand.z, -1.0);
        assert!(
            matrices
                .iter()
                .flat_map(|matrix| matrix.m.iter().flatten())
                .all(|value| value.is_finite())
        );
    }

    #[test]
    fn model_matrices_reject_wrong_pose_size() {
        let rig = TransformRig::new(vec![RigJoint::root("body", Transform3D::default())]).unwrap();
        let error = rig
            .model_matrices(&TransformPose::default(), Mat4::IDENTITY)
            .unwrap_err();

        assert_eq!(
            error,
            RigError::PoseSizeMismatch {
                expected: 1,
                actual: 0,
            }
        );
    }

    #[test]
    fn transform_blend_uses_shortest_rotation_path() {
        let degrees = std::f32::consts::PI / 180.0;
        let from = Transform3D {
            rotation: Vec3::new(0.0, 179.0 * degrees, 0.0),
            ..Transform3D::default()
        };
        let to = Transform3D {
            rotation: Vec3::new(0.0, -179.0 * degrees, 0.0),
            ..Transform3D::default()
        };

        let halfway = blend_transform(from, to, 0.5);

        assert!((halfway.rotation.y.abs() - std::f32::consts::PI).abs() < 0.0001);
    }

    #[test]
    fn pose_blend_rejects_mismatched_sizes() {
        let one = TransformPose::new(vec![Transform3D::default()]);
        let two = TransformPose::new(vec![Transform3D::default(); 2]);

        assert_eq!(
            one.blended(&two, 0.5).unwrap_err(),
            RigError::PoseSizeMismatch {
                expected: 1,
                actual: 2,
            }
        );
    }

    #[test]
    fn pose_smoothing_is_stable_across_time_step_sizes() {
        let start = TransformPose::new(vec![transform(Vec3::ZERO)]);
        let target = TransformPose::new(vec![transform(Vec3::new(10.0, 2.0, -4.0))]);
        let mut single_step = start.clone();
        let mut split_steps = start;

        single_step.smooth_towards(&target, 4.0, 1.0).unwrap();
        for _ in 0..10 {
            split_steps.smooth_towards(&target, 4.0, 0.1).unwrap();
        }

        let single = single_step.local(0).unwrap().position;
        let split = split_steps.local(0).unwrap().position;
        assert_near(single.x, split.x);
        assert_near(single.y, split.y);
        assert_near(single.z, split.z);
    }

    #[test]
    fn invalid_or_negative_smoothing_time_does_not_advance_pose() {
        let target = TransformPose::new(vec![transform(Vec3::new(10.0, 0.0, 0.0))]);
        let mut pose = TransformPose::new(vec![transform(Vec3::ZERO)]);

        pose.smooth_towards(&target, 4.0, -0.1).unwrap();

        assert_eq!(pose.local(0).unwrap().position, Vec3::ZERO);
        assert_eq!(animation_smoothing(f32::NAN, 1.0), 0.0);
        assert_eq!(animation_smoothing(4.0, f32::INFINITY), 1.0);
    }
}
