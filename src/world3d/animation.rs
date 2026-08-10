use super::*;

pub fn bob_transform(
    mut transform: Transform3D,
    time: f32,
    animation: BobAnimation,
) -> Transform3D {
    let wave = ((time * animation.frequency + animation.phase) * std::f32::consts::TAU).sin();
    transform.position.y += wave * animation.amplitude;
    transform
}

pub fn spin_transform(
    mut transform: Transform3D,
    time: f32,
    animation: SpinAnimation,
) -> Transform3D {
    let delta = animation.axis * (time * animation.radians_per_second);
    transform.rotation += delta;
    transform
}

pub fn flicker_light(mut light: PointLight, time: f32, animation: FlickerAnimation) -> PointLight {
    let wave = ((time * animation.frequency + animation.phase) * std::f32::consts::TAU).sin();
    light.intensity = (animation.base_intensity + wave * animation.amplitude).max(0.0);
    light
}
