use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum GizmoMode { #[default] Translate, Rotate, Scale }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GizmoAxis { X, Y, Z, All }

#[derive(Default, Resource)]
pub struct GizmoState {
    pub mode: GizmoMode,
    pub hovered: Option<GizmoAxis>,
    pub active: Option<(GizmoAxis, Vec3, Vec2)>,
}

impl GizmoState {
    pub fn is_busy(&self) -> bool { self.hovered.is_some() || self.active.is_some() }
}

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct TopGizmos;

fn axis_vec(axis: GizmoAxis) -> Vec3 {
    match axis { GizmoAxis::X => Vec3::X, GizmoAxis::Y => Vec3::Z, GizmoAxis::Z => Vec3::Y, GizmoAxis::All => Vec3::ONE }
}

fn axis_color(axis: GizmoAxis, hot: bool) -> Color {
    if hot { return Color::srgb(1.0, 0.95, 0.2); }
    match axis {
        GizmoAxis::X => Color::srgb(0.95, 0.22, 0.22),
        GizmoAxis::Y => Color::srgb(0.22, 0.9, 0.3),
        GizmoAxis::Z => Color::srgb(0.25, 0.55, 1.0),
        GizmoAxis::All => Color::WHITE,
    }
}

fn ray_axis_t(ray: Ray3d, origin: Vec3, dir: Vec3) -> Option<f32> {
    let w0 = origin - ray.origin;
    let a = dir.dot(dir);
    let b = dir.dot(*ray.direction);
    let c = ray.direction.dot(*ray.direction);
    let d = dir.dot(w0);
    let e = ray.direction.dot(w0);
    let denom = a * c - b * b;
    if denom.abs() < 1e-5 { return None; }
    Some((b * e - c * d) / denom)
}

pub fn update(
    mut gizmos: Gizmos<TopGizmos>,
    mut state: ResMut<GizmoState>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut map: NonSendMut<Map>,
    mut ctx: bevy_egui::EguiContexts,
    camera: Query<(&Camera, &GlobalTransform)>,
    mut selected: Query<(&actor::Actor, &mut Transform), With<actor::Selected>>,
) {
    let egui_ctx = ctx.ctx_mut();
    if !egui_ctx.wants_keyboard_input() {
        if keys.just_pressed(KeyCode::Digit1) { state.mode = GizmoMode::Translate; }
        if keys.just_pressed(KeyCode::Digit2) { state.mode = GizmoMode::Rotate; }
        if keys.just_pressed(KeyCode::Digit3) { state.mode = GizmoMode::Scale; }
        if keys.just_pressed(KeyCode::Space) {
            state.mode = match state.mode {
                GizmoMode::Translate => GizmoMode::Rotate,
                GizmoMode::Rotate => GizmoMode::Scale,
                GizmoMode::Scale => GizmoMode::Translate,
            };
        }
    }

    if selected.is_empty() { state.hovered = None; state.active = None; return; }

    egui::Area::new(egui::Id::new("gizmo_toolbar"))
        .anchor(egui::Align2::RIGHT_TOP, (-14.0, 14.0))
        .show(egui_ctx, |ui| {
            egui::Frame::window(ui.style()).inner_margin(6.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(state.mode == GizmoMode::Translate, "Move [1]").clicked() { state.mode = GizmoMode::Translate; }
                    if ui.selectable_label(state.mode == GizmoMode::Rotate, "Rotate [2]").clicked() { state.mode = GizmoMode::Rotate; }
                    if ui.selectable_label(state.mode == GizmoMode::Scale, "Scale [3]").clicked() { state.mode = GizmoMode::Scale; }
                });
            });
        });

    let mut center = Vec3::ZERO;
    let mut count = 0.0;
    for (_, tf) in selected.iter() { center += tf.translation; count += 1.0; }
    center /= count;

    let Ok((cam, cam_tf)) = camera.get_single() else { return };
    let dist = cam_tf.translation().distance(center).max(0.5);
    let len = dist * 0.16;
    let radius = dist * 0.14;

    if mouse.just_released(MouseButton::Left) { state.active = None; }

    let cursor = egui_ctx.pointer_latest_pos();
    let ray = cursor.and_then(|p| cam.viewport_to_world(cam_tf, p));

    if state.active.is_none() {
        state.hovered = None;
        if let (Some(p), Some(r)) = (cursor, ray) {
            if !egui_ctx.is_pointer_over_area() {
                let mut best = 18.0_f32;
                for ax in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
                    let dir = axis_vec(ax);
                    if state.mode == GizmoMode::Rotate {
                        if let Some(d) = r.intersect_plane(center, InfinitePlane3d::new(dir)) {
                            let hit = r.origin + *r.direction * d;
                            if (hit.distance(center) - radius).abs() < len * 0.22 {
                                if let Some(sp) = cam.world_to_viewport(cam_tf, hit) {
                                    let px = sp.distance(p);
                                    if px < best { best = px; state.hovered = Some(ax); }
                                }
                            }
                        }
                    } else if let Some(t) = ray_axis_t(r, center, dir) {
                        if t >= 0.0 && t <= len * 1.15 {
                            if let Some(sp) = cam.world_to_viewport(cam_tf, center + dir * t) {
                                let px = sp.distance(p);
                                if px < best { best = px; state.hovered = Some(ax); }
                            }
                        }
                    }
                }
                if state.mode == GizmoMode::Scale {
                    if let Some(sp) = cam.world_to_viewport(cam_tf, center) {
                        if sp.distance(p) < 16.0 { state.hovered = Some(GizmoAxis::All); }
                    }
                }
            }
        }
        if mouse.just_pressed(MouseButton::Left) {
            if let (Some(ax), Some(p), Some(r)) = (state.hovered, cursor, ray) {
                let t0 = if ax == GizmoAxis::All { 0.0 } else { ray_axis_t(r, center, axis_vec(ax)).unwrap_or(0.0) };
                state.active = Some((ax, center + axis_vec(ax) * t0, p));
            }
        }
    }

    if let (Some((ax, prev_pt, prev_px)), Some(p), Some(r), Some((map, ..))) = (state.active, cursor, ray, &mut map.0) {
        let dir = axis_vec(ax);
        match state.mode {
            GizmoMode::Translate => {
                if let Some(t) = ray_axis_t(r, center, dir) {
                    let cur_pt = center + dir * t;
                    let delta = cur_pt - prev_pt;
                    for (actor, mut tf) in selected.iter_mut() {
                        actor.add_location(map, delta);
                        tf.translation += delta;
                    }
                    state.active = Some((ax, cur_pt, p));
                }
            }
            GizmoMode::Rotate => {
                let dpx = (p.x - prev_px.x) * 0.012;
                if dpx.abs() > 0.0 {
                    let rot = Quat::from_axis_angle(dir, dpx);
                    for (actor, mut tf) in selected.iter_mut() {
                        actor.combine_rotation(map, rot);
                        tf.rotation = rot * tf.rotation;
                    }
                    state.active = Some((ax, prev_pt, p));
                }
            }
            GizmoMode::Scale => {
                let factor = (1.0 + (p.x - prev_px.x) * 0.008).clamp(0.2, 5.0);
                if (factor - 1.0).abs() > 1e-4 {
                    let s = match ax {
                        GizmoAxis::X => Vec3::new(factor, 1.0, 1.0),
                        GizmoAxis::Y => Vec3::new(1.0, 1.0, factor),
                        GizmoAxis::Z => Vec3::new(1.0, factor, 1.0),
                        GizmoAxis::All => Vec3::splat(factor),
                    };
                    for (actor, mut tf) in selected.iter_mut() {
                        actor.mul_scale(map, s);
                        tf.scale *= s;
                    }
                    state.active = Some((ax, prev_pt, p));
                }
            }
        }
    }

    let active_ax = state.active.map(|(a, _, _)| a).or(state.hovered);
    for ax in [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z] {
        let dir = axis_vec(ax);
        let col = axis_color(ax, active_ax == Some(ax));
        match state.mode {
            GizmoMode::Translate => {
                gizmos.arrow(center, center + dir * len, col);
            }
            GizmoMode::Rotate => {
                let rot = Quat::from_rotation_arc(Vec3::Z, dir);
                gizmos.circle(center, Dir3::new_unchecked(dir), radius, col);
                let _ = rot;
            }
            GizmoMode::Scale => {
                let tip = center + dir * len;
                gizmos.line(center, tip, col);
                gizmos.cuboid(Transform::from_translation(tip).with_scale(Vec3::splat(len * 0.14)), col);
            }
        }
    }
    if state.mode == GizmoMode::Scale {
        gizmos.cuboid(Transform::from_translation(center).with_scale(Vec3::splat(len * 0.18)), axis_color(GizmoAxis::All, active_ax == Some(GizmoAxis::All)));
    }
}
