use std::ops::AddAssign;
#[cfg(not(feature = "rustv"))]
use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[cfg(not(feature = "rustv"))]
impl Vec2 {
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn normalized(self) -> Self {
        let len = self.len();
        if len > 0.0001 {
            self * (1.0 / len)
        } else {
            self
        }
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[cfg(not(feature = "rustv"))]
impl Add for Vec2 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

#[cfg(not(feature = "rustv"))]
impl Sub for Vec2 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

#[cfg(not(feature = "rustv"))]
impl Mul<f32> for Vec2 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

#[cfg(not(feature = "rustv"))]
impl Div<f32> for Vec2 {
    type Output = Self;

    fn div(self, rhs: f32) -> Self::Output {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

#[cfg(not(feature = "rustv"))]
impl Vec3 {
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    pub fn normalized(self) -> Self {
        let len = self.len();
        if len > 0.0001 { self / len } else { self }
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

#[cfg(not(feature = "rustv"))]
impl Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl AddAssign for Vec3 {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

#[cfg(not(feature = "rustv"))]
impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

#[cfg(not(feature = "rustv"))]
impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

#[cfg(not(feature = "rustv"))]
impl Div<f32> for Vec3 {
    type Output = Self;

    fn div(self, rhs: f32) -> Self::Output {
        Self::new(self.x / rhs, self.y / rhs, self.z / rhs)
    }
}

/// A unit quaternion used for stable 3D orientation and skeletal animation.
///
/// [`Quat::slerp`] always follows the shortest arc and normalizes its result,
/// avoiding the axis wrapping and drift that Euler animation introduces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    pub const fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }
}

#[cfg(not(feature = "rustv"))]
impl Quat {
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let length = axis.len();
        if !length.is_finite() || length <= 0.000_001 || !angle.is_finite() {
            return Self::IDENTITY;
        }
        let axis = axis / length;
        let (sin, cos) = (angle * 0.5).sin_cos();
        Self::new(axis.x * sin, axis.y * sin, axis.z * sin, cos).normalized()
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w
    }

    pub fn len_squared(self) -> f32 {
        self.dot(self)
    }

    pub fn normalized(self) -> Self {
        let length_squared = self.len_squared();
        if !length_squared.is_finite() || length_squared <= 0.000_000_000_001 {
            Self::IDENTITY
        } else {
            let inverse_length = length_squared.sqrt().recip();
            Self::new(
                self.x * inverse_length,
                self.y * inverse_length,
                self.z * inverse_length,
                self.w * inverse_length,
            )
        }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }

    /// Interpolates two rotations along the shortest spherical arc.
    pub fn slerp(self, target: Self, amount: f32) -> Self {
        let amount = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let from = self.normalized();
        let mut to = target.normalized();
        let mut dot = from.dot(to);

        // q and -q encode the same orientation. Flipping one endpoint makes
        // interpolation choose the short route instead of rotating the long way.
        if dot < 0.0 {
            to = Self::new(-to.x, -to.y, -to.z, -to.w);
            dot = -dot;
        }

        if dot > 0.999_5 {
            return Self::new(
                from.x + (to.x - from.x) * amount,
                from.y + (to.y - from.y) * amount,
                from.z + (to.z - from.z) * amount,
                from.w + (to.w - from.w) * amount,
            )
            .normalized();
        }

        let angle = dot.clamp(-1.0, 1.0).acos();
        let sin_angle = angle.sin();
        if sin_angle.abs() <= 0.000_001 {
            return from;
        }
        let from_weight = ((1.0 - amount) * angle).sin() / sin_angle;
        let to_weight = (amount * angle).sin() / sin_angle;
        Self::new(
            from.x * from_weight + to.x * to_weight,
            from.y * from_weight + to.y * to_weight,
            from.z * from_weight + to.z * to_weight,
            from.w * from_weight + to.w * to_weight,
        )
        .normalized()
    }

    pub fn rotate_vector(self, vector: Vec3) -> Vec3 {
        let rotation = self.normalized();
        let vector_quat = Self::new(vector.x, vector.y, vector.z, 0.0);
        let rotated = rotation * vector_quat * rotation.conjugate();
        Vec3::new(rotated.x, rotated.y, rotated.z)
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(not(feature = "rustv"))]
impl Mul for Quat {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        Self::new(
            self.w * rhs.x + self.x * rhs.w + self.y * rhs.z - self.z * rhs.y,
            self.w * rhs.y - self.x * rhs.z + self.y * rhs.w + self.z * rhs.x,
            self.w * rhs.z + self.x * rhs.y - self.y * rhs.x + self.z * rhs.w,
            self.w * rhs.w - self.x * rhs.x - self.y * rhs.y - self.z * rhs.z,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub m: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Self = Self {
        m: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };
}

#[cfg(not(feature = "rustv"))]
impl Mat4 {
    pub fn translation(offset: Vec3) -> Self {
        let mut mat = Self::IDENTITY;
        mat.m[0][3] = offset.x;
        mat.m[1][3] = offset.y;
        mat.m[2][3] = offset.z;
        mat
    }

    pub fn scale(scale: Vec3) -> Self {
        Self {
            m: [
                [scale.x, 0.0, 0.0, 0.0],
                [0.0, scale.y, 0.0, 0.0],
                [0.0, 0.0, scale.z, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn rotation_y(angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self {
            m: [
                [cos, 0.0, sin, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [-sin, 0.0, cos, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn rotation_x(angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self {
            m: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, cos, -sin, 0.0],
                [0.0, sin, cos, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn rotation_z(angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self {
            m: [
                [cos, -sin, 0.0, 0.0],
                [sin, cos, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn rotation_quat(rotation: Quat) -> Self {
        let rotation = rotation.normalized();
        let (x, y, z, w) = (rotation.x, rotation.y, rotation.z, rotation.w);
        Self {
            m: [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - z * w),
                    2.0 * (x * z + y * w),
                    0.0,
                ],
                [
                    2.0 * (x * y + z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - x * w),
                    0.0,
                ],
                [
                    2.0 * (x * z - y * w),
                    2.0 * (y * z + x * w),
                    1.0 - 2.0 * (x * x + y * y),
                    0.0,
                ],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self::translation(translation) * Self::rotation_quat(rotation) * Self::scale(scale)
    }

    /// Builds `translation * yaw(Y) * pitch(X) * roll(Z) * scale` directly.
    ///
    /// Scene transforms use this exact Euler order. Expanding the affine
    /// matrix avoids four general 4x4 multiplications for every submitted
    /// instance while preserving the established transform convention.
    pub fn from_euler_trs(translation: Vec3, rotation: Vec3, scale: Vec3) -> Self {
        if rotation.x == 0.0 && rotation.z == 0.0 {
            if rotation.y == 0.0 {
                return Self {
                    m: [
                        [scale.x, 0.0, 0.0, translation.x],
                        [0.0, scale.y, 0.0, translation.y],
                        [0.0, 0.0, scale.z, translation.z],
                        [0.0, 0.0, 0.0, 1.0],
                    ],
                };
            }
            // Survey-static architecture, props, and road dressing almost
            // exclusively rotate around Y. Avoid two redundant libm calls
            // for every such transform while producing the exact same affine
            // matrix as the general yaw/pitch/roll expansion below.
            let (yaw_sin, yaw_cos) = rotation.y.sin_cos();
            return Self {
                m: [
                    [yaw_cos * scale.x, 0.0, yaw_sin * scale.z, translation.x],
                    [0.0, scale.y, 0.0, translation.y],
                    [-yaw_sin * scale.x, 0.0, yaw_cos * scale.z, translation.z],
                    [0.0, 0.0, 0.0, 1.0],
                ],
            };
        }
        let (pitch_sin, pitch_cos) = rotation.x.sin_cos();
        let (yaw_sin, yaw_cos) = rotation.y.sin_cos();
        let (roll_sin, roll_cos) = rotation.z.sin_cos();
        Self {
            m: [
                [
                    (yaw_cos * roll_cos + yaw_sin * pitch_sin * roll_sin) * scale.x,
                    (-yaw_cos * roll_sin + yaw_sin * pitch_sin * roll_cos) * scale.y,
                    yaw_sin * pitch_cos * scale.z,
                    translation.x,
                ],
                [
                    pitch_cos * roll_sin * scale.x,
                    pitch_cos * roll_cos * scale.y,
                    -pitch_sin * scale.z,
                    translation.y,
                ],
                [
                    (-yaw_sin * roll_cos + yaw_cos * pitch_sin * roll_sin) * scale.x,
                    (yaw_sin * roll_sin + yaw_cos * pitch_sin * roll_cos) * scale.y,
                    yaw_cos * pitch_cos * scale.z,
                    translation.z,
                ],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Self {
        let f = 1.0 / (fov_y * 0.5).tan();
        Self {
            m: [
                [f / aspect.max(0.001), 0.0, 0.0, 0.0],
                [0.0, f, 0.0, 0.0],
                [
                    0.0,
                    0.0,
                    (far + near) / (near - far),
                    (2.0 * far * near) / (near - far),
                ],
                [0.0, 0.0, -1.0, 0.0],
            ],
        }
    }

    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        let f = (target - eye).normalized();
        let s = f.cross(up.normalized()).normalized();
        let u = s.cross(f);
        Self {
            m: [
                [s.x, s.y, s.z, -s.dot(eye)],
                [u.x, u.y, u.z, -u.dot(eye)],
                [-f.x, -f.y, -f.z, f.dot(eye)],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn transform_point(self, point: Vec3) -> [f32; 4] {
        let v = [point.x, point.y, point.z, 1.0];
        [
            self.m[0][0] * v[0] + self.m[0][1] * v[1] + self.m[0][2] * v[2] + self.m[0][3],
            self.m[1][0] * v[0] + self.m[1][1] * v[1] + self.m[1][2] * v[2] + self.m[1][3],
            self.m[2][0] * v[0] + self.m[2][1] * v[1] + self.m[2][2] * v[2] + self.m[2][3],
            self.m[3][0] * v[0] + self.m[3][1] * v[1] + self.m[3][2] * v[2] + self.m[3][3],
        ]
    }

    pub fn transform_vector(self, vector: Vec3) -> Vec3 {
        Vec3::new(
            self.m[0][0] * vector.x + self.m[0][1] * vector.y + self.m[0][2] * vector.z,
            self.m[1][0] * vector.x + self.m[1][1] * vector.y + self.m[1][2] * vector.z,
            self.m[2][0] * vector.x + self.m[2][1] * vector.y + self.m[2][2] * vector.z,
        )
    }

    /// Transforms a surface normal by the inverse transpose of this matrix's
    /// upper-left 3x3 transform.
    ///
    /// Unlike [`Self::transform_vector`], this preserves perpendicularity when
    /// a mesh uses non-uniform scale. Singular transforms fall back to the
    /// ordinary vector transform so malformed or deliberately flat instances
    /// still produce a finite direction.
    pub fn transform_normal(self, normal: Vec3) -> Vec3 {
        transform_normal_with_matrix(self.normal_matrix(), normal)
    }

    /// Computes the inverse-transpose upper 3x3 used to transform normals.
    ///
    /// Renderers should compute this once per model transform and reuse it for
    /// every vertex. Singular transforms return the ordinary upper 3x3, which
    /// matches [`Self::transform_normal`]'s finite fallback.
    pub fn normal_matrix(self) -> [[f32; 3]; 3] {
        let [a, b, c] = [self.m[0][0], self.m[0][1], self.m[0][2]];
        let [d, e, f] = [self.m[1][0], self.m[1][1], self.m[1][2]];
        let [g, h, i] = [self.m[2][0], self.m[2][1], self.m[2][2]];
        let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if determinant.abs() <= 0.000_001 {
            return [[a, b, c], [d, e, f], [g, h, i]];
        }
        let inv_det = determinant.recip();
        [
            [
                (e * i - f * h) * inv_det,
                (f * g - d * i) * inv_det,
                (d * h - e * g) * inv_det,
            ],
            [
                (c * h - b * i) * inv_det,
                (a * i - c * g) * inv_det,
                (b * g - a * h) * inv_det,
            ],
            [
                (b * f - c * e) * inv_det,
                (c * d - a * f) * inv_det,
                (a * e - b * d) * inv_det,
            ],
        ]
    }

    pub fn is_finite(self) -> bool {
        self.m.iter().flatten().all(|value| value.is_finite())
    }
}

#[cfg(not(feature = "rustv"))]
fn transform_normal_with_matrix(matrix: [[f32; 3]; 3], normal: Vec3) -> Vec3 {
    Vec3::new(
        matrix[0][0] * normal.x + matrix[0][1] * normal.y + matrix[0][2] * normal.z,
        matrix[1][0] * normal.x + matrix[1][1] * normal.y + matrix[1][2] * normal.z,
        matrix[2][0] * normal.x + matrix[2][1] * normal.y + matrix[2][2] * normal.z,
    )
    .normalized()
}

#[cfg(not(feature = "rustv"))]
impl Mul for Mat4 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        let mut m = [[0.0; 4]; 4];
        for (row, values) in m.iter_mut().enumerate() {
            for (col, value) in values.iter_mut().enumerate() {
                *value = self.m[row][0] * rhs.m[0][col]
                    + self.m[row][1] * rhs.m[1][col]
                    + self.m[row][2] * rhs.m[2][col]
                    + self.m[row][3] * rhs.m[3][col];
            }
        }
        Self { m }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn r(self) -> u8 {
        self.r
    }

    pub const fn g(self) -> u8 {
        self.g
    }

    pub const fn b(self) -> u8 {
        self.b
    }
}

#[cfg(not(feature = "rustv"))]
impl Color {
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        Self::rgb(
            (self.r as f32 + (other.r as f32 - self.r as f32) * amount) as u8,
            (self.g as f32 + (other.g as f32 - self.g as f32) * amount) as u8,
            (self.b as f32 + (other.b as f32 - self.b as f32) * amount) as u8,
        )
    }

    pub fn multiply(self, other: Self) -> Self {
        Self::rgb(
            ((self.r as u16 * other.r as u16) / 255) as u8,
            ((self.g as u16 * other.g as u16) / 255) as u8,
            ((self.b as u16 * other.b as u16) / 255) as u8,
        )
    }

    pub fn shade(self, amount: f32) -> Self {
        Self::rgb(
            ((self.r as f32 * amount).clamp(0.0, 255.0)) as u8,
            ((self.g as f32 * amount).clamp(0.0, 255.0)) as u8,
            ((self.b as f32 * amount).clamp(0.0, 255.0)) as u8,
        )
    }

    pub fn argb(self) -> u32 {
        0xff00_0000 | ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }
}

#[cfg(test)]
mod tests {
    use super::{Mat4, Quat, Vec3};

    #[test]
    fn normal_transform_preserves_perpendicularity_under_non_uniform_scale() {
        let tangent = Vec3::new(1.0, 1.0, 0.0).normalized();
        let normal = Vec3::new(-1.0, 1.0, 0.0).normalized();
        let transform = Mat4::rotation_y(0.7) * Mat4::scale(Vec3::new(3.0, 0.5, 2.0));

        let transformed_tangent = transform.transform_vector(tangent).normalized();
        let transformed_normal = transform.transform_normal(normal);

        assert!(transformed_tangent.dot(transformed_normal).abs() < 0.0001);
    }

    #[test]
    fn normal_transform_ignores_translation() {
        let normal = Vec3::new(0.0, 1.0, 0.0);
        let transform = Mat4::translation(Vec3::new(100.0, -20.0, 5.0));

        assert_eq!(transform.transform_normal(normal), normal);
    }

    #[test]
    fn quaternion_axis_angle_matches_existing_y_rotation() {
        let rotation = Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
        let quaternion_result = rotation.rotate_vector(Vec3::X);
        let matrix_result = Mat4::rotation_quat(rotation).transform_vector(Vec3::X);
        let euler_result = Mat4::rotation_y(std::f32::consts::FRAC_PI_2).transform_vector(Vec3::X);

        assert!((quaternion_result - Vec3::new(0.0, 0.0, -1.0)).len() < 0.0001);
        assert!((matrix_result - euler_result).len() < 0.0001);
    }

    #[test]
    fn direct_euler_trs_matches_the_established_matrix_order() {
        for (translation, rotation, scale) in [
            (Vec3::ZERO, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)),
            (
                Vec3::new(-4.0, 7.5, 18.0),
                Vec3::new(0.0, 1.73, 0.0),
                Vec3::new(0.52, -2.0, 4.25),
            ),
            (
                Vec3::new(8.0, -3.0, 2.0),
                Vec3::new(0.37, -1.12, 0.24),
                Vec3::new(-2.0, 0.75, 3.4),
            ),
        ] {
            let expanded = Mat4::from_euler_trs(translation, rotation, scale);
            let composed = Mat4::translation(translation)
                * Mat4::rotation_y(rotation.y)
                * Mat4::rotation_x(rotation.x)
                * Mat4::rotation_z(rotation.z)
                * Mat4::scale(scale);
            for (expanded, composed) in expanded.m.iter().flatten().zip(composed.m.iter().flatten())
            {
                assert!((expanded - composed).abs() < 0.000_01);
            }
        }
    }

    #[test]
    fn quaternion_slerp_uses_shortest_arc_and_stays_normalized() {
        let degrees = std::f32::consts::PI / 180.0;
        let from = Quat::from_axis_angle(Vec3::Y, 170.0 * degrees);
        let to = Quat::from_axis_angle(Vec3::Y, -170.0 * degrees);
        let halfway = from.slerp(to, 0.5);
        let forward = halfway.rotate_vector(Vec3::Z);

        assert!((halfway.len_squared() - 1.0).abs() < 0.0001);
        assert!((forward - Vec3::new(0.0, 0.0, -1.0)).len() < 0.0001);
    }

    #[test]
    fn invalid_quaternion_input_falls_back_to_identity() {
        assert_eq!(Quat::new(0.0, 0.0, 0.0, 0.0).normalized(), Quat::IDENTITY);
        assert_eq!(
            Quat::from_axis_angle(Vec3::ZERO, std::f32::consts::PI),
            Quat::IDENTITY
        );
        assert!(Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 2.0, 3.0)).is_finite());
    }
}
