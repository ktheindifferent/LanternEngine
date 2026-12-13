//! Keep Lantern's public constructors, constants, operators and layouts.
//! These conversions copy fields explicitly. They make no assumption about
//! the layout of a Rust tuple, array or host struct.
use super::*;
use crate::{Color, Mat4, Quat, Vec2, Vec3};
use std::ops::{Add, Div, Mul, Sub};

macro_rules! vector {
    ($native:ident, $record:ident, $($field:ident => $key:ident),+) => {
        impl From<$native> for $record {
            #[inline]
            fn from(v: $native) -> Self {
                Self { $($key: v.$field),+ }
            }
        }
        impl From<$record> for $native {
            #[inline]
            fn from(v: $record) -> Self {
                Self { $($field: v.$key),+ }
            }
        }
    };
}

vector!(Vec2, rv_V2, x => p_x, y => p_y);
vector!(Vec3, rv_V3, x => p_x, y => p_y, z => p_z);
vector!(Quat, rv_Quaternion, x => p_x, y => p_y, z => p_z, w => p_w);

impl From<[f32; 4]> for rv_Row {
    #[inline]
    fn from([p_x, p_y, p_z, p_w]: [f32; 4]) -> Self {
        Self { p_x, p_y, p_z, p_w }
    }
}

impl From<rv_Row> for [f32; 4] {
    #[inline]
    fn from(v: rv_Row) -> Self {
        [v.p_x, v.p_y, v.p_z, v.p_w]
    }
}

impl From<Mat4> for rv_Matrix {
    #[inline]
    fn from(m: Mat4) -> Self {
        let [a, b, c, d] = m.m;
        Self {
            p_a: a.into(),
            p_b: b.into(),
            p_c: c.into(),
            p_d: d.into(),
        }
    }
}

impl From<rv_Matrix> for Mat4 {
    #[inline]
    fn from(m: rv_Matrix) -> Self {
        Self {
            m: [m.p_a.into(), m.p_b.into(), m.p_c.into(), m.p_d.into()],
        }
    }
}

macro_rules! vector_ops {
    ($v:ty, $len:ident, $normalize:ident, $dot:ident, $finite:ident,
     $add:ident, $sub:ident, $mul:ident, $div:ident) => {
        impl $v {
            #[inline]
            pub fn len(self) -> f32 {
                $len(self.into())
            }
            #[inline]
            pub fn normalized(self) -> Self {
                $normalize(self.into()).into()
            }
            #[inline]
            pub fn dot(self, other: Self) -> f32 {
                $dot(self.into(), other.into())
            }
            #[inline]
            pub fn is_finite(self) -> bool {
                $finite(self.into())
            }
        }
        impl Add for $v {
            type Output = Self;
            #[inline]
            fn add(self, rhs: Self) -> Self {
                $add(self.into(), rhs.into()).into()
            }
        }
        impl Sub for $v {
            type Output = Self;
            #[inline]
            fn sub(self, rhs: Self) -> Self {
                $sub(self.into(), rhs.into()).into()
            }
        }
        impl Mul<f32> for $v {
            type Output = Self;
            #[inline]
            fn mul(self, rhs: f32) -> Self {
                $mul(self.into(), rhs).into()
            }
        }
        impl Div<f32> for $v {
            type Output = Self;
            #[inline]
            fn div(self, rhs: f32) -> Self {
                $div(self.into(), rhs).into()
            }
        }
    };
}
vector_ops!(
    Vec2,
    rv_length2,
    rv_normalize2,
    rv_dot2,
    rv_finite2,
    rv_add2,
    rv_sub2,
    rv_scale2,
    rv_div2
);
vector_ops!(
    Vec3,
    rv_length3,
    rv_normalize3,
    rv_dot3,
    rv_finite3,
    rv_add3,
    rv_sub3,
    rv_scale3,
    rv_div3
);

impl Vec3 {
    #[inline]
    pub fn cross(self, other: Self) -> Self {
        rv_cross(self.into(), other.into()).into()
    }
}

impl Quat {
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        rv_axis_angle(axis.into(), angle).into()
    }
    #[inline]
    pub fn dot(self, other: Self) -> f32 {
        rv_dot_quat(self.into(), other.into())
    }
    #[inline]
    pub fn len_squared(self) -> f32 {
        self.dot(self)
    }
    pub fn normalized(self) -> Self {
        rv_unit_quat(self.into()).into()
    }
    pub fn is_finite(self) -> bool {
        rv_finite_quat(self.into())
    }
    /// Interpolates two rotations along the shortest spherical arc.
    pub fn slerp(self, target: Self, amount: f32) -> Self {
        rv_slerp(self.into(), target.into(), amount).into()
    }
    pub fn rotate_vector(self, vector: Vec3) -> Vec3 {
        rv_rotate_vector(self.into(), vector.into()).into()
    }
}

impl Mul for Quat {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        rv_mul_quat(self.into(), rhs.into()).into()
    }
}

impl Mat4 {
    pub fn translation(offset: Vec3) -> Self {
        rv_translation(offset.into()).into()
    }
    pub fn scale(scale: Vec3) -> Self {
        rv_scaling(scale.into()).into()
    }
    pub fn rotation_y(angle: f32) -> Self {
        rv_rotation_y(angle).into()
    }
    pub fn rotation_x(angle: f32) -> Self {
        rv_rotation_x(angle).into()
    }
    pub fn rotation_z(angle: f32) -> Self {
        rv_rotation_z(angle).into()
    }
    pub fn rotation_quat(rotation: Quat) -> Self {
        rv_rotation_quat(rotation.into()).into()
    }
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        rv_from_trs(translation.into(), rotation.into(), scale.into()).into()
    }
    /// Builds `translation * yaw(Y) * pitch(X) * roll(Z) * scale` directly.
    pub fn from_euler_trs(translation: Vec3, rotation: Vec3, scale: Vec3) -> Self {
        rv_from_euler_trs(translation.into(), rotation.into(), scale.into()).into()
    }
    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Self {
        rv_perspective(fov_y, aspect, near, far).into()
    }
    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        rv_look_at(eye.into(), target.into(), up.into()).into()
    }
    #[inline]
    pub fn transform_point(self, point: Vec3) -> [f32; 4] {
        rv_transform_point(self.into(), point.into()).into()
    }
    #[inline]
    pub fn transform_vector(self, vector: Vec3) -> Vec3 {
        rv_transform_vector(self.into(), vector.into()).into()
    }
    /// Transforms and normalizes a surface normal, including non-uniform scales.
    pub fn transform_normal(self, normal: Vec3) -> Vec3 {
        rv_transform_normal(self.into(), normal.into()).into()
    }
    /// The inverse transpose of the upper 3x3, or that 3x3 for singular transforms.
    pub fn normal_matrix(self) -> [[f32; 3]; 3] {
        let rows = rv_normal_matrix(self.into());
        [rows.p_a, rows.p_b, rows.p_c].map(|v| [v.p_x, v.p_y, v.p_z])
    }
    pub fn is_finite(self) -> bool {
        rv_finite_matrix(self.into())
    }
}

impl Mul for Mat4 {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        rv_mul_matrix(self.into(), rhs.into()).into()
    }
}

impl Color {
    #[inline]
    fn unpack(value: u64) -> Self {
        Self::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }
    #[inline]
    pub fn mix(self, other: Self, amount: f32) -> Self {
        Self::unpack(rv_color_mix(
            self.argb().into(),
            other.argb().into(),
            amount,
        ))
    }
    #[inline]
    pub fn multiply(self, other: Self) -> Self {
        Self::unpack(rv_color_multiply(self.argb().into(), other.argb().into()))
    }
    #[inline]
    pub fn shade(self, amount: f32) -> Self {
        Self::unpack(rv_color_shade(self.argb().into(), amount))
    }
    #[inline]
    pub fn argb(self) -> u32 {
        rv_argb(self.r().into(), self.g().into(), self.b().into()) as u32
    }
}
