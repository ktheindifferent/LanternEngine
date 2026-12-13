//! Paired with scripts/check-rustv.sh. Compare the public APIs of both
//! engines without a window, GPU, network or game assets.
use lantern_engine::*;
use std::cell::RefCell;
use std::io::{self, Write};

struct Cases(u32);

impl Cases {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn number(&mut self) -> f32 {
        (self.next() as i32) as f32 / 536870912.0
    }

    fn vector(&mut self) -> Vec3 {
        Vec3::new(self.number(), self.number(), self.number())
    }
}

fn main() -> io::Result<()> {
    let mode = if cfg!(feature = "rustv") {
        "rustv"
    } else {
        "rust"
    };
    assert_eq!(
        std::env::args().nth(1).as_deref(),
        Some(mode),
        "use scripts/check-rustv.sh to run both engines"
    );
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut cases = Cases(0xadc0ffee);
    for i in 0..4096 {
        // Debug prints round-trippable decimals, including signed zero. NaN
        // payload bits aren't part of the engine contract.
        macro_rules! record {
            ($name:literal, $($item:expr),+ $(,)?) => {
                writeln!(out, "{} {} {:?}", i, $name, ($($item,)+))?
            }
        }
        let a = cases.vector();
        let b = cases.vector();
        let t = cases.number();
        let angle = match i % 32 {
            0 => 0.0,
            1 => -0.0,
            2 => 0.0000001,
            3 => f32::INFINITY,
            4 => f32::NAN,
            _ => cases.number(),
        };
        let v = Vec2::new(a.x, a.y);
        let w = Vec2::new(b.x, b.y);
        record!(
            "vec2",
            v + w,
            v - w,
            v * t,
            v / t,
            v.len(),
            v.normalized(),
            v.dot(w),
            v.is_finite()
        );
        record!(
            "vec3",
            a + b,
            a - b,
            a * t,
            a / t,
            a.len(),
            a.normalized(),
            a.dot(b),
            a.cross(b),
            a.is_finite()
        );
        let q = Quat::from_axis_angle(a, angle);
        let r = match i % 5 {
            0 => Quat::new(-q.x, -q.y, -q.z, -q.w),
            1 => Quat::new(0.0, 0.0, 0.0, 0.0),
            2 => q,
            _ => Quat::new(b.x, b.y, b.z, t),
        };
        record!(
            "rotation",
            q,
            r.normalized(),
            q * r,
            q.slerp(r, angle),
            r.rotate_vector(a),
            r.dot(q),
            r.len_squared(),
            r.is_finite()
        );
        let scale = if i % 4 == 0 {
            Vec3::new(t, 0.0, -1.0)
        } else {
            cases.vector()
        };
        let angles = match i % 3 {
            0 => Vec3::ZERO,
            1 => Vec3::new(0.0, angle, 0.0),
            _ => b,
        };
        let model = Mat4::from_euler_trs(a, angles, scale);
        record!(
            "matrix",
            model,
            Mat4::from_trs(a, q, scale),
            Mat4::rotation_x(angle) * Mat4::rotation_y(t) * Mat4::rotation_z(angle),
            model.is_finite()
        );
        record!(
            "normals",
            model.normal_matrix(),
            model.transform_normal(a),
            model.transform_vector(b),
            model.transform_point(b)
        );
        let c = Color::rgb(i as u8, (i >> 4) as u8, cases.next() as u8);
        let d = Color::rgb(cases.next() as u8, cases.next() as u8, cases.next() as u8);
        record!(
            "color",
            c.argb(),
            c.mix(d, angle),
            c.multiply(d),
            d.shade(t)
        );

        let camera = Camera2D {
            pos: v,
            angle: t,
            fov: angle,
        };
        let width = i % 257;
        record!(
            "2d view",
            camera.forward(),
            camera.right(),
            camera.ray_dir(i, width),
            camera.project_x(w, width)
        );
        let dir = match i % 7 {
            0 => Vec2::new(0.0, 0.0),
            1 => Vec2::new(1.0, 0.0),
            2 => Vec2::new(0.0, -1.0),
            _ => w,
        };
        let mut cells = Vec::new();
        let hit = cast_grid_ray(v, dir, i % 19, |x, y| {
            cells.push((x, y));
            if x.abs() + y.abs() > 11 { 7 } else { 0 }
        });
        record!("grid", cells, hit.dist, hit.wall_u, hit.cell, hit.side);
        let mut view = Camera3D {
            pos: a,
            yaw: angle,
            pitch: b.y,
            ..Camera3D::default()
        };
        view.add_mouse_look(v.x, v.y, 0.02);
        let projection = view.view_projection(t);
        let screen = Vec2::new(width as f32, 720.0);
        record!(
            "3d view",
            view,
            view.forward(),
            view.right(),
            view.up(),
            view.view_matrix(),
            view.projection_matrix(t),
            projection,
            view.screen_ray(w * 100.0, screen)
        );
        let bounds = Aabb::from_center_size(b, Vec3::new(a.x.abs(), a.y.abs(), a.z.abs()));
        let other = bounds.translated(a);
        let ray = Ray3::new(a, if i % 3 == 0 { Vec3::Y } else { b - a });
        record!(
            "bounds",
            bounds,
            bounds.center(),
            bounds.size(),
            bounds.corners(),
            bounds.contains(b),
            bounds.union(other),
            bounds.intersects(other),
            resolve_aabb_move(bounds, a, [other])
        );
        record!("ray", ray, ray.point_at(t), bounds.ray_intersection(ray, t));
        let frustum = Frustum::from_matrix(projection);
        let plane = Plane::new(a.x, a.y, a.z, t);
        record!(
            "visibility",
            plane,
            plane.distance(b),
            frustum.intersects_aabb(bounds),
            frustum.intersects_transformed_aabb(bounds, model),
            transform_aabb(bounds, model),
            transform_aabb(bounds, projection)
        );

        let mut input = Input::default();
        input.mouse_dx = v.x;
        input.mouse_dy = v.y;
        for (axis, value) in [
            (GamepadAxis::LeftX, v.x * 0.25),
            (GamepadAxis::LeftY, v.y * 0.25),
            (GamepadAxis::RightX, w.x * 0.25),
            (GamepadAxis::RightY, angle * 0.25),
            (GamepadAxis::LeftTrigger, angle),
        ] {
            input.set_gamepad_axis(axis, value);
        }
        input.set_gamepad_button_down(GamepadButton::East, i % 9 == 0);
        input.set_gamepad_button_pressed(GamepadButton::South, i % 5 == 0);
        for (bit, key) in [Key::A, Key::D, Key::W, Key::S, Key::LeftShift, Key::C]
            .into_iter()
            .enumerate()
        {
            input.set_key_down(key, i & (1 << bit) != 0);
        }
        input.set_key_pressed(Key::Space, i % 7 == 0);
        record!(
            "stick",
            input.gamepad_left_stick(angle),
            input.gamepad_right_stick(angle),
            input.gamepad_axis(GamepadAxis::LeftTrigger)
        );
        let mut player = FirstPersonController {
            velocity: b,
            grounded: i % 3 != 2,
            eye_height: if i % 2 == 0 { 1.65 } else { 1.05 },
            gamepad_invert_y: i % 6 == 0,
            ..FirstPersonController::default()
        };
        let dt = match i % 17 {
            0 => -0.5,
            1 => 0.0,
            2 => 1.0,
            _ => 1.0 / 60.0,
        };
        let queries = RefCell::new(Vec::new());
        let ground = |p: Vec3, h: f32| {
            queries.borrow_mut().push(("floor", p, h));
            p.x * 0.05 - 1.25
        };
        let blocked = |p: Vec3, h: f32| {
            queries.borrow_mut().push(("block", p, h));
            p.x > 1.0 || p.z < -1.0 || (h > 1.25 && p.y > 1.6)
        };
        player.update(&input, &mut view, dt, ground, blocked);
        record!(
            "controller",
            view,
            player.velocity,
            player.eye_height,
            player.is_crouched(),
            player.grounded,
            queries.take()
        );
        let stick = if i % 4 == 0 {
            Vec2::new(angle, 0.0)
        } else {
            w * 0.25
        };
        player.update_with_movement(
            &mut view,
            dt,
            stick,
            i % 2 == 0,
            i % 5 == 0,
            |p| ground(p, 0.0),
            |p| blocked(p, 0.0),
        );
        record!(
            "locomotion",
            view,
            player.velocity,
            player.eye_height,
            player.is_crouched(),
            player.grounded,
            queries.take()
        );
    }
    out.flush()
}
