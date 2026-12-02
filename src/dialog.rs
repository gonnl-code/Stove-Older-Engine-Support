use unreal_asset::types::PackageIndexTrait;
use unreal_asset::exports::ExportBaseTrait;

use super::*;

pub fn open(
    trigger: Trigger<triggers::Open>,
    commands: Commands,
    actors: Query<Entity, With<actor::Actor>>,
    mut notif: EventWriter<Notif>,
    appdata: ResMut<AppData>,
    client: ResMut<Client>,
    map: NonSendMut<Map>,
    registry: ResMut<Registry>,
    meshes: ResMut<Assets<Mesh>>,
    materials: ResMut<Assets<unlit::Unlit>>,
    images: ResMut<Assets<Image>>,
    content: Res<Content>,
    consts: Res<Constants>,
) {
    let Some(path) = trigger.event().0.clone().or_else(|| {
        rfd::FileDialog::new()
            .set_title("open map")
            .add_filter("maps", &["umap"])
            .pick_file()
    }) else {
        return;
    };
    let asset = match asset::open(&path, appdata.version()) {
        Ok(asset) => asset,
        Err(e) => {
            notif.send(Notif {
                message: e.to_string(),
                kind: Error,
            });
            return;
        }
    };
    let name: Option<String> = path.to_str().map(|s| s.into());
    open_asset(
        name.as_deref(),
        Some(path),
        asset,
        commands,
        actors,
        notif,
        appdata,
        client,
        map,
        registry,
        meshes,
        materials,
        images,
        content,
        consts,
    );
}

pub fn from_content(
    trigger: Trigger<triggers::FromContent>,
    commands: Commands,
    actors: Query<Entity, With<actor::Actor>>,
    mut notif: EventWriter<Notif>,
    appdata: ResMut<AppData>,
    client: ResMut<Client>,
    map: NonSendMut<Map>,
    registry: ResMut<Registry>,
    meshes: ResMut<Assets<Mesh>>,
    materials: ResMut<Assets<unlit::Unlit>>,
    images: ResMut<Assets<Image>>,
    content: Res<Content>,
    consts: Res<Constants>,
) {
    let name = &trigger.event().0;
    match &trigger.event().1 {
        GamePath::Loose(path) => {
            let asset = match asset::open(path, appdata.version()) {
                Ok(asset) => asset,
                Err(e) => {
                    notif.send(Notif {
                        message: e.to_string(),
                        kind: Error,
                    });
                    return;
                }
            };
            open_asset(
                Some(name),
                None,
                asset,
                commands,
                actors,
                notif,
                appdata,
                client,
                map,
                registry,
                meshes,
                materials,
                images,
                content,
                consts,
            );
        }
        GamePath::Packed(path) => {
            let Some(asset) = content.paks.iter().find_map(|(pak_file, pak)| {
                let pak_file = &mut std::io::BufReader::new(std::fs::File::open(pak_file).ok()?);
                match unreal_asset::Asset::new(
                    super::Wrapper::Bytes(std::io::Cursor::new(pak.get(path, pak_file).ok()?)),
                    pak.get(&path.replace(".umap", ".uexp"), pak_file)
                        .ok()
                        .map(std::io::Cursor::new)
                        .map(super::Wrapper::Bytes),
                    appdata.version(),
                    None,
                ) {
                    Ok(asset) => Some(asset),
                    Err(e) => {
                        notif.send(Notif {
                            message: e.to_string(),
                            kind: Error,
                        });
                        None
                    }
                }
            }) else {
                return;
            };
            open_asset(
                Some(name),
                None,
                asset,
                commands,
                actors,
                notif,
                appdata,
                client,
                map,
                registry,
                meshes,
                materials,
                images,
                content,
                consts,
            );
        }
    }
}

fn open_asset(
    name: Option<&str>,
    path: Option<std::path::PathBuf>,
    asset: super::Asset,
    mut commands: Commands,
    actors: Query<Entity, With<actor::Actor>>,
    mut notif: EventWriter<Notif>,
    appdata: ResMut<AppData>,
    mut client: ResMut<Client>,
    mut map: NonSendMut<Map>,
    mut registry: ResMut<Registry>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<unlit::Unlit>>,
    mut images: ResMut<Assets<Image>>,
    content: Res<Content>,
    consts: Res<Constants>,
) {
    use discord_rich_presence::DiscordIpc;
    if let (Some(client), Some(name)) = (client.0.as_mut(), name) {
        let _ = client.set_activity(
            activity()
                .details("currently editing:")
                .state(name.split('\\').last().unwrap_or_default()),
        );
    }
    for actor in actors.iter() {
        commands.entity(actor).despawn_recursive();
    }
    let cache = config()
        .filter(|_| appdata.cache)
        .map(|path| path.join("cache"));
    let version = appdata.version();
    let mut batch = std::collections::BTreeMap::<_, Vec<_>>::new();
    let mut export_names: Vec<_> = asset
        .asset_data
        .exports
        .iter()
        .map(|ex| ex.get_base_export().object_name.get_owned_content())
        .collect();
    for i in actor::get_actors(&asset) {
        let (path, actor) = match actor::Actor::new(&asset, i) {
            Ok(actor) => actor,
            Err(e) => {
                notif.send(Notif {
                    message: e.to_string(),
                    kind: Warning,
                });
                continue;
            }
        };
        export_names[i.index as usize - 1] = actor.name.clone();
        match batch.get_mut(&path) {
            Some(vec) => vec.push(actor),
            None => {
                batch.insert(path, vec![actor]);
            }
        }
    }
    let keys = batch.keys().flatten().cloned().collect::<Vec<_>>();
    let mut multi_meshes = std::collections::HashMap::<
        String,
        Vec<(Handle<Mesh>, Option<Handle<unlit::Unlit>>)>,
    >::new();
    std::thread::scope(|s| {
        let threads: Vec<_> = keys
            .into_iter()
            .map(|path| {
                s.spawn(|| {
                    // capture path
                    let path = path;
                    match asset::get(&content, cache.as_deref(), &path, version, |asset, _| {
                        Ok(extras::get_mesh_info(asset)?)
                    }) {
                        Some((positions, indices, uvs, mats, mat_data)) => {
                            let uvs: Vec<_> = uvs.into_iter().map(|uv| uv[0]).collect();
                            let mut sections: Vec<(usize, Mesh)> = Vec::new();
                            if mat_data.is_empty() {
                                let mesh = Mesh::new(
                                    bevy::render::render_resource::PrimitiveTopology::TriangleList,
                                    default(),
                                )
                                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
                                .with_inserted_indices(bevy::render::mesh::Indices::U32(indices))
                                .with_computed_normals();
                                sections.push((0, mesh));
                            }  else {
                                for &(mat_idx, first_idx, index_count) in &mat_data {
                                    let start = first_idx as usize;
                                    let end = (start + index_count as usize).min(indices.len());
                                    if start >= end {
                                        continue;
                                    }
                                    let mesh = Mesh::new(
                                        bevy::render::render_resource::PrimitiveTopology::TriangleList,
                                        default(),
                                    )
                                    .with_inserted_attribute(
                                        Mesh::ATTRIBUTE_POSITION,
                                        positions.clone(),
                                    )
                                    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs.clone())
                                    .with_inserted_indices(bevy::render::mesh::Indices::U32(
                                        indices[start..end].to_vec(),
                                    ))
                                    .with_computed_normals();
                                    sections.push((mat_idx as usize, mesh));
                                }
                            }
                            Ok((path, sections, mats))
                        }
                        None => Err(path),
                    }
                })
            })
            .collect();
        for thread in threads {
            match thread.join() {
             Ok(Ok((path, sections, mats))) => {
                 let mut slot_tex_paths: Vec<Option<String>> = vec![None; mats.len()];
                 if appdata.textures {
                     for (slot_idx, mat) in mats.iter().enumerate() {
                         if registry.mats.contains_key(mat) {
                             slot_tex_paths[slot_idx] = Some(mat.clone());
                             continue;
                         }
                    let mut paths = if let Some(direct_tex) = mat.strip_prefix("INLINE_TEX:") {
                        vec![direct_tex.to_string()]
                    } else {
                        Vec::new()
                    };
                    let mut to_visit = if paths.is_empty() { vec![mat.clone()] } else { Vec::new() };
                    let mut visited = std::collections::HashSet::new();
                    if path.contains("carpet") || path.contains("armchair") || path.contains("sofa") || path.contains("coat") || path.contains("wire") { if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("stove_debug.log") { use std::io::Write; let _ = writeln!(f, "CHECK mesh={} mat={}", path, mat); } }
                    let mut mat_tint: Option<LinearRgba> = None;
                    while let Some(cur_mat) = to_visit.pop() {
                        if !visited.insert(cur_mat.clone()) {
                            continue;
                        }
                        if let Some((texs, parents, tint)) = asset::get(
                            &content,
                            cache.as_deref(),
                            &cur_mat,
                            version,

                            |m, _| {
                                let mut parents = Vec::new();
                                for imp in &m.imports {
                                    if imp.class_name == "Material"
                                        || imp.class_name == "MaterialInstanceConstant"
                                    {
                                        if let Some(mut outer) = m.get_import(imp.outer_index) {
                                            while outer.outer_index.is_import() {
                                                let Some(next) = m.get_import(outer.outer_index) else {
                                                    break;
                                                };
                                                outer = next;
                                            }
                                            parents.push(
                                                outer.object_name.get_owned_content(),
                                            );
                                        }
                                    }
                                }
                                let tint = extras::get_mat_tint(&m);
                                let texs = extras::get_tex_paths(m);
                                Ok((texs, parents, tint))
                            },
                        ) {
                            if mat_tint.is_none() {
                                mat_tint = tint;
                            }
                            paths.extend(texs);
                            to_visit.extend(parents);
                        }
                    }
                        for tex_path in paths {
                            if path.contains("carpet") || path.contains("armchair") || path.contains("sofa") || path.contains("coat") || path.contains("wire") { let res = asset::get(&content, cache.as_deref(), &tex_path, version, |tex, bulk| Ok(extras::get_tex_info(tex, bulk).map_err(|e| { if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("stove_debug.log") { use std::io::Write; let _ = writeln!(f, "TEX ERR {} -> {}", tex_path, e); } e })?)); if res.is_none() { if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("stove_debug.log") { use std::io::Write; let _ = writeln!(f, "TEX NOT FOUND {}", tex_path); } } }
                            if let Some((false, width, height, data)) = asset::get(
                                &content,
                                cache.as_deref(),
                                &tex_path,
                                version,

                                |tex, bulk| Ok(extras::get_tex_info(tex, bulk)?),
                            ) {
                                let image = Image {
                                    data,
                                    texture_descriptor: bevy::render::render_resource::TextureDescriptor {
                                        label: None,
                                        size: bevy::render::render_resource::Extent3d {
                                            width,
                                            height,
                                            depth_or_array_layers: 1,
                                        },
                                        mip_level_count: 1,
                                        sample_count: 1,
                                        dimension: bevy::render::render_resource::TextureDimension::D2,
                                        format: bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
                                        usage:
                                            bevy::render::render_resource::TextureUsages::TEXTURE_BINDING,
                                        view_formats: &[
                                            bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
                                        ],
                                    },
                                    sampler: bevy::render::texture::ImageSampler::Descriptor(
                                        bevy::render::texture::ImageSamplerDescriptor {
                                            address_mode_u: bevy::render::texture::ImageAddressMode::Repeat,
                                            address_mode_v: bevy::render::texture::ImageAddressMode::Repeat,
                                            address_mode_w: bevy::render::texture::ImageAddressMode::Repeat,
                                            ..default()
                                        },
                                    ),
                                    ..default()
                                };
                                registry.mats.insert(
                                    mat.clone(),
                                    materials.add(unlit::Unlit {
                                        texture: images.add(image),
                                        tint: mat_tint.unwrap_or(LinearRgba::WHITE),
                                    }),
                                );
                                slot_tex_paths[slot_idx] = Some(mat.clone());
                                break;
                            }
                        }
                        if slot_tex_paths[slot_idx].is_none() {
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("stove_debug.log") { use std::io::Write; let _ = writeln!(f, "MAT FAIL mesh={} slot={} mat={}", path, slot_idx, mat); }
                            if let Some(tint) = mat_tint {
                                let white_px = Image {
                                    data: vec![255, 255, 255, 255],
                                    texture_descriptor: bevy::render::render_resource::TextureDescriptor {
                                        label: None,
                                        size: bevy::render::render_resource::Extent3d {
                                            width: 1,
                                            height: 1,
                                            depth_or_array_layers: 1,
                                        },
                                        mip_level_count: 1,
                                        sample_count: 1,
                                        dimension: bevy::render::render_resource::TextureDimension::D2,
                                        format: bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
                                        usage:
                                            bevy::render::render_resource::TextureUsages::TEXTURE_BINDING,
                                        view_formats: &[
                                            bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
                                        ],
                                    },
                                    ..default()
                                };
                                registry.mats.insert(
                                    mat.clone(),
                                    materials.add(unlit::Unlit {
                                        texture: images.add(white_px),
                                        tint,
                                    }),
                                );
                                slot_tex_paths[slot_idx] = Some(mat.clone());
                            }
                        }
                    }
                }
                 if mats.is_empty() { if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("stove_debug.log") { use std::io::Write; let _ = writeln!(f, "NO MATS ON MESH: {}", path); } }
                 let mut built_sections = Vec::with_capacity(sections.len());
                 for (mat_idx, submesh) in sections {
                     let mat_handle = slot_tex_paths
                         .get(mat_idx)
                         .and_then(|opt| opt.as_ref())
                         .and_then(|mat_key| registry.mats.get(mat_key))
                         .cloned();
                     built_sections.push((meshes.add(submesh), mat_handle));
                 }
                 if let Some((first_mesh, first_mat)) = built_sections.first() {
                     registry.meshes.insert(
                         path.clone(),
                         (
                             first_mesh.clone(),
                             first_mat.as_ref().and_then(|_| {
                                 slot_tex_paths.first().and_then(|o| o.clone())
                             }),
                         ),
                     );
                 }
                 multi_meshes.insert(path, built_sections);
             }
                Ok(Err(path)) => {
                    notif.send(Notif {
                        message: format!("couldn't find the mesh at {path}"),
                        kind: egui_notify::ToastLevel::Warning,
                    });
                    batch.remove(&Some(path));
                }
                Err(_) => continue,
            }
        }
    });
    for (path, actors) in batch {
        match path {
         Some(ref path) => {
             let Some(sections) = multi_meshes.get(path) else {
                 continue;
             };
             for actor in actors {
                 let transform = actor.transform(&asset);
                 if let Some(((first_mesh, first_mat), rest)) = sections.split_first() {
                     let mut entity = commands.spawn((
                         MaterialMeshBundle {
                             mesh: first_mesh.clone_weak(),
                             material: first_mat
                                 .as_ref()
                                 .map(|m| m.clone_weak())
                                 .unwrap_or(consts.grid.clone_weak()),
                             transform,
                             ..default()
                         },
                         bevy_mod_raycast::deferred::RaycastMesh::<()>::default(),
                         actor,
                     ));
                     if !rest.is_empty() {
                         entity.with_children(|parent| {
                             for (sub_mesh, sub_mat) in rest {
                                 parent.spawn((
                                     MaterialMeshBundle {
                                         mesh: sub_mesh.clone(),
                                         material: sub_mat
                                             .as_ref()
                                             .map(|m| m.clone())
                                             .unwrap_or(consts.grid.clone_weak()),
                                         ..default()
                                     },
                                     bevy_mod_raycast::deferred::RaycastMesh::<()>::default(),
                                 ));
                             }
                         });
                     }
                 }
             }
         }
            None => {
                for actor in actors {
                    commands
                        .spawn((
                            MaterialMeshBundle {
                                mesh: consts.cube.clone_weak(),
                                material: consts.unselected.clone_weak(),
                                transform: actor.transform(&asset),
                                ..default()
                            },
                            bevy::pbr::wireframe::NoWireframe,
                            actor,
                        ))
                        .with_children(|parent| {
                            parent.spawn((
                                consts.bounds.clone_weak(),
                                SpatialBundle {
                                    visibility: Visibility::Hidden,
                                    ..default()
                                },
                                bevy_mod_raycast::deferred::RaycastMesh::<()>::default(),
                            ));
                        });
                }
                continue;
            }
        }
    }
    let import_names = asset
        .imports
        .iter()
        .map(|ex| ex.object_name.get_owned_content())
        .collect();
    map.0 = Some((asset, path, export_names, import_names));
    notif.send(Notif {
        message: "map opened".into(),
        kind: Success,
    });
}

pub fn save_as(
    trigger: Trigger<triggers::SaveAs>,
    mut notif: EventWriter<Notif>,
    appdata: Res<AppData>,
    mut map: NonSendMut<Map>,
) {
    let Some((map, path, ..)) = &mut map.0 else {
        notif.send(Notif {
            message: "no map to save".into(),
            kind: Error,
        });
        return;
    };
    if trigger.event().0 || path.is_none() {
        if let Some(new) = rfd::FileDialog::new()
            .set_title("save map as")
            .add_filter("maps", &["umap"])
            .save_file()
        {
            *path = Some(new);
        }
    }
    let Some(path) = path else { return };
    match asset::save(map, path) {
        Ok(_) => {
            // literally no idea why std::process::Command doesn't work
            #[cfg(target_os = "windows")]
            const PATH: &str = "./script.bat";
            #[cfg(not(target_os = "windows"))]
            const PATH: &str = "./script.sh";
            for line in appdata.script.lines() {
                if let Err(e) = std::fs::write(PATH, line) {
                    notif.send(Notif {
                        message: format!("failed to make save script: {e}"),
                        kind: Error,
                    });
                }
                match std::process::Command::new(PATH)
                    .stdout(std::process::Stdio::piped())
                    .output()
                {
                    Ok(out) => notif.send(Notif {
                        message: String::from_utf8(out.stdout).unwrap_or_default(),
                        kind: Success,
                    }),
                    Err(e) => notif.send(Notif {
                        message: format!("failed to run save script: {e}"),
                        kind: Error,
                    }),
                };
            }
            if !appdata.script.is_empty() {
                if let Err(e) = std::fs::remove_file(PATH) {
                    notif.send(Notif {
                        message: format!("failed to remove save script: {e}"),
                        kind: Error,
                    });
                }
            }
            notif.send(Notif {
                message: "map saved".into(),
                kind: Success,
            });
        }
        Err(e) => {
            notif.send(Notif {
                message: e.to_string(),
                kind: Error,
            });
        }
    }
}

pub fn add_pak(_: Trigger<triggers::AddPak>, mut commands: Commands, mut appdata: ResMut<AppData>) {
    if let Some(path) = rfd::FileDialog::new()
        .set_title("add pak folder")
        .pick_folder()
        .and_then(|path| path.to_str().map(str::to_string))
    {
        appdata.pak = Some(appdata.paks.len());
        appdata.paks.push((path, String::new()));
        commands.trigger(triggers::LoadPaks);
    }
}

pub fn transplant_from(
    _: Trigger<triggers::TransplantFrom>,
    mut notif: EventWriter<Notif>,
    appdata: ResMut<AppData>,
    map: NonSend<Map>,
    mut transplant: NonSendMut<Transplant>,
) {
    if map.0.is_none() {
        notif.send(Notif {
            message: "no map to transplant into".into(),
            kind: Error,
        });
        return;
    };
    let Some(path) = rfd::FileDialog::new()
        .set_title("open map")
        .add_filter("maps", &["umap"])
        .pick_file()
    else {
        return;
    };
    match asset::open(path, appdata.version()) {
        Ok(donor) => {
            // no need for verbose warnings here
            let actors: Vec<_> = actor::get_actors(&donor)
                .into_iter()
                .filter_map(|index| {
                    actor::Actor::new(&donor, index)
                        .ok()
                        .map(|(_, actor)| actor)
                })
                .collect();
            let selected = Vec::with_capacity(actors.len());
            transplant.0 = Some((donor, actors, selected));
        }
        Err(e) => {
            notif.send(Notif {
                message: e.to_string(),
                kind: Error,
            });
        }
    }
}

pub fn transplant_into(
    _: Trigger<triggers::TransplantInto>,
    commands: Commands,
    mut notif: EventWriter<Notif>,
    appdata: ResMut<AppData>,
    mut map: NonSendMut<Map>,
    selected: Query<&actor::Actor, With<actor::Selected>>,
    actors: Query<Entity, With<actor::Actor>>,
    client: ResMut<Client>,
    registry: ResMut<Registry>,
    meshes: ResMut<Assets<Mesh>>,
    materials: ResMut<Assets<unlit::Unlit>>,
    images: ResMut<Assets<Image>>,
    content: Res<Content>,
    consts: Res<Constants>,
) {
    let Some((donor, ..)) = &mut map.0 else {
        notif.send(Notif {
            message: "no map to transplant into".into(),
            kind: Error,
        });
        return;
    };
    if selected.is_empty() {
        notif.send(Notif {
            message: "no actors selected to transplant".into(),
            kind: Error,
        });
        return;
    }
    let Some(path) = rfd::FileDialog::new()
        .set_title("open map")
        .add_filter("maps", &["umap"])
        .pick_file()
    else {
        return;
    };
    let mut recipient = match asset::open(&path, appdata.version()) {
        Ok(recipient) => recipient,
        Err(e) => {
            notif.send(Notif {
                message: e.to_string(),
                kind: Error,
            });
            return;
        }
    };
    for actor in selected.iter() {
        actor.transplant(&mut recipient, donor, &mut vec![], &mut vec![]);
        notif.send(Notif {
            message: format!("transplanted {}", actor.name),
            kind: Success,
        });
    }
    open_asset(
        None,
        Some(path),
        recipient,
        commands,
        actors,
        notif,
        appdata,
        client,
        map,
        registry,
        meshes,
        materials,
        images,
        content,
        consts,
    );
}
