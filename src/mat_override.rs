use super::*;
#[derive(Default)]
struct MatNode { dirs: std::collections::BTreeMap<String, MatNode>, items: Vec<(String, String)> }
fn draw_tree(ui: &mut egui::Ui, node: &MatNode, chosen: &mut Option<String>) {
    for (dir, child) in &node.dirs { ui.collapsing(dir, |ui| draw_tree(ui, child, chosen)); }
    for (name, full) in &node.items { if ui.selectable_label(false, name).on_hover_text(full).clicked() { *chosen = Some(full.clone()); } }
}
pub(crate) fn draw_and_apply(
    mut ctx: bevy_egui::EguiContexts, appdata: Res<AppData>, content: Res<Content>, consts: Res<Constants>,
    mut commands: Commands, mut map: NonSendMut<Map>, mut registry: ResMut<Registry>,
    mut materials: ResMut<Assets<unlit::Unlit>>, mut images: ResMut<Assets<Image>>,
    mut mat_ui: ResMut<MatOverrideUi>,
    mut actors: Query<(Entity, &mut actor::Actor)>,
    mut slot_meshes: Query<(Entity, &actor::MeshSlot, &mut Handle<unlit::Unlit>, Option<&Parent>)>,
) {
    let clear_slot = mat_ui.clear.take();
    let mut apply_slot: Option<(Entity, usize, String)> = None;
    if let Some((target_ent, slot, ref mut search)) = mat_ui.picker {
        let (mut open, mut chosen) = (true, None);
        egui::Window::new("Select mat to override").anchor(egui::Align2::CENTER_CENTER, (0.0, 0.0)).default_size((340.0, 420.0)).collapsible(false).open(&mut open).show(ctx.ctx_mut(), |ui| {
            ui.horizontal(|ui| { ui.label("Search:"); ui.add(egui::TextEdit::singleline(search).hint_text("filter materials...")); });
            ui.separator();
            let q = search.to_ascii_lowercase();
            if !q.is_empty() {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for p in &content.materials {
                        let short = p.rsplit("/").next().unwrap_or(p);
                        if short.to_ascii_lowercase().contains(&q) || p.to_ascii_lowercase().contains(&q) {
                            if ui.selectable_label(false, short).on_hover_text(p).clicked() { chosen = Some(p.clone()); }
                        }
                    }
                });
            } else {
                let mut root = MatNode::default();
                for p in &content.materials {
                    let parts: Vec<&str> = p.trim_start_matches("/").split("/").collect();
                    if parts.is_empty() { continue; }
                    let mut cur = &mut root;
                    for d in &parts[..parts.len() - 1] { cur = cur.dirs.entry((*d).to_string()).or_default(); }
                    cur.items.push((parts[parts.len() - 1].to_string(), p.clone()));
                }
                egui::ScrollArea::vertical().show(ui, |ui| draw_tree(ui, &root, &mut chosen));
            }
        });
        if let Some(p) = chosen { apply_slot = Some((target_ent, slot, p)); mat_ui.picker = None; } else if !open { mat_ui.picker = None; }
    }
    let pending = apply_slot.map(|(e, s, p)| (e, s, Some(p))).or_else(|| clear_slot.map(|(e, s)| (e, s, None)));
    if let (Some((target_ent, slot, new_mat)), Some((map, _, _, imports))) = (pending, &mut map.0) {
        if let Ok((_, mut actor)) = actors.get_mut(target_ent) {
            actor.set_override_material(map, imports, slot, new_mat.as_deref());
            let cache = config().filter(|_| appdata.cache).map(|p| p.join("cache"));
            let handle = if let Some(ref mat_path) = new_mat {
                if !registry.mats.contains_key(mat_path) && appdata.textures {
                    let (mut texs, mut visited, mut to_visit) = (Vec::new(), std::collections::HashSet::new(), vec![mat_path.clone()]);
                    let (mut tint, mut amode) = (None, None);
                    while let Some(cur) = to_visit.pop() {
                        if !visited.insert(cur.clone()) { continue; }
                        if let Some((tx, pr, tn, am)) = asset::get(&content, cache.as_deref(), &cur, appdata.version(), |m, _| {
                            use unreal_asset::{cast, properties::{Property, PropertyDataTrait}, types::PackageIndexTrait, exports::ExportNormalTrait};
                            let mut pr = Vec::new();
                            for ex in &m.asset_data.exports {
                                if let Some(norm) = ex.get_normal_export() {
                                    if let Some(obj) = norm.properties.iter().find(|p| p.get_name() == "Parent").and_then(|p| cast!(Property, ObjectProperty, p)) {
                                        if let Some(mut o) = m.get_import(obj.value) {
                                            while o.outer_index.is_import() { let Some(n) = m.get_import(o.outer_index) else { break }; o = n; }
                                            let (b, num) = (o.object_name.get_owned_content(), o.object_name.get_number());
                                            pr.push(if num > 0 { format!("{b}_{}", num - 1) } else { b });
                                        }
                                    }
                                }
                            }
                            let tn = extras::get_mat_tint(&m); let am = extras::get_mat_alpha_mode(&m);
                            Ok((extras::get_tex_paths(m), pr, tn, am))
                        }) {
                            if tint.is_none() { tint = tn; } if amode.is_none() { amode = am; }
                            texs.extend(tx); to_visit.extend(pr);
                        }
                    }
                    for tx in texs {
                        if let Some((false, w, h, data)) = asset::get(&content, cache.as_deref(), &tx, appdata.version(), |t, b| Ok(extras::get_tex_info(t, b)?)) {
                            if amode.is_none() && data.chunks_exact(4).filter(|p| p[3] < 200).count() * 100 > (w * h) as usize { amode = Some(AlphaMode::Mask(0.33)); }
                            let img = Image { data, texture_descriptor: bevy::render::render_resource::TextureDescriptor { label: None, size: bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: bevy::render::render_resource::TextureDimension::D2, format: bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb, usage: bevy::render::render_resource::TextureUsages::TEXTURE_BINDING, view_formats: &[bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb] }, sampler: bevy::render::texture::ImageSampler::Descriptor(bevy::render::texture::ImageSamplerDescriptor { address_mode_u: bevy::render::texture::ImageAddressMode::Repeat, address_mode_v: bevy::render::texture::ImageAddressMode::Repeat, address_mode_w: bevy::render::texture::ImageAddressMode::Repeat, ..default() }), ..default() };
                            registry.mats.insert(mat_path.clone(), materials.add(unlit::Unlit { texture: images.add(img), tint: tint.unwrap_or(LinearRgba::WHITE), alpha_cutoff: match amode { Some(AlphaMode::Mask(c)) => c, Some(AlphaMode::Blend) => 0.1, _ => -1.0 }, alpha_mode: amode.unwrap_or(AlphaMode::Opaque) }));
                            break;
                        }
                    }
                }
                registry.mats.get(mat_path).map(|m| m.clone_weak()).unwrap_or_else(|| consts.grid.clone_weak())
            } else { consts.grid.clone_weak() };
            for (sub_ent, mesh_slot, mut mat_handle, parent) in slot_meshes.iter_mut() {
                if (sub_ent == target_ent || parent.map(|p| p.get() == target_ent).unwrap_or(false)) && mesh_slot.0 == slot { *mat_handle = handle.clone_weak(); }
            }
        }
    }
    for (sub_ent, mesh_slot, _, parent) in slot_meshes.iter() {
        let is_target = mat_ui.highlight.map(|(e, s)| (sub_ent == e || parent.map(|p| p.get() == e).unwrap_or(false)) && mesh_slot.0 == s).unwrap_or(false);
        if is_target {
            commands.entity(sub_ent).insert(bevy_mod_outline::OutlineBundle { outline: bevy_mod_outline::OutlineVolume { visible: true, colour: bevy::prelude::Color::srgb(0.0, 1.0, 1.0), width: 22.0 }, ..Default::default() });
        } else if parent.is_some() { commands.entity(sub_ent).remove::<bevy_mod_outline::OutlineBundle>(); }
    }
}
