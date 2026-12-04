use super::Asset;
use unreal_asset::{
    cast,
    error::Error,
    exports::{Export, ExportBaseTrait, ExportNormalTrait},
    properties::{Property, PropertyDataTrait},
    reader::archive_trait::ArchiveTrait,
    types::{fname::FName, PackageIndex, PackageIndexTrait},
};

mod delete;
mod duplicate;
mod transform;
mod transplant;
mod ui;

pub const LOCATION: &str = "RelativeLocation";
pub const ROTATION: &str = "RelativeRotation";
pub const SCALE: &str = "RelativeScale3D";

#[derive(bevy::prelude::Bundle)]
pub struct SelectedBundle {
    selected: Selected,
    outline: bevy_mod_outline::OutlineBundle,
}

impl Default for SelectedBundle {
    fn default() -> Self {
        Self {
            selected: Selected,
            outline: bevy_mod_outline::OutlineBundle {
                outline: bevy_mod_outline::OutlineVolume {
                    visible: true,
                    colour: bevy::prelude::Color::srgb(1.0, 1.0, 0.5),
                    width: 15.0,
                },
                ..Default::default()
            },
        }
    }
}

#[derive(bevy::prelude::Component)]
pub struct Selected;

#[derive(bevy::prelude::Component)]
pub struct Matched;

#[derive(bevy::prelude::Component)]
pub struct Actor {
    pub export: usize,
    transform: usize,
    pub name: String,
    pub display: String,
    pub class: String,
    pub override_mats: Vec<Option<String>>,
}

impl Actor {
    fn index(&self) -> PackageIndex {
        PackageIndex::new(self.export as i32 + 1)
    }

    pub fn new(asset: &Asset, package: PackageIndex) -> Result<(Option<String>, Self), Error> {
        if package.index == 0 {
            return Err(Error::invalid_package_index(
                "actor was null reference".to_string(),
            ));
        }
        let export = package.index as usize - 1;
        let Some(ex) = asset.get_export(package) else {
            return Err(Error::invalid_package_index(format!(
                "failed to find actor at index {}",
                package.index
            )));
        };
        let Some(norm) = ex.get_normal_export() else {
            return Err(Error::no_data(format!(
                "actor at index {} failed to parse",
                package.index
            )));
        };
        let name = norm.base_export.object_name.get_owned_content();
        let display = format!("{name} ({})", export + 1);
        let class = asset
            .get_import(norm.base_export.class_index)
            .map(|import| import.object_name.get_owned_content())
            .unwrap_or_default();

        let resolve_pkg = |val: PackageIndex| -> Option<String> {
            let mut imp = asset.get_import(val)?;
            while imp.outer_index.is_import() {
                imp = asset.get_import(imp.outer_index)?;
            }
            let base = imp.object_name.get_owned_content();
            let num = imp.object_name.get_number();
            Some(if num > 0 { format!("{}_{}", base, num - 1) } else { base })
        };

        let find_sm = |idx: PackageIndex| -> Option<(PackageIndex, Vec<Option<String>>)> {
            let comp = asset.get_export(idx).and_then(Export::get_normal_export)?;
            let sm = comp.properties.iter().rev().find_map(|prop| {
                cast!(Property, ObjectProperty, prop).filter(|_| prop.get_name() == "StaticMesh")
            })?.value;
            let overrides = comp.properties.iter().rev()
                .find_map(|prop| cast!(Property, ArrayProperty, prop).filter(|_| prop.get_name() == "OverrideMaterials"))
                .map(|arr| arr.value.iter().map(|e| cast!(Property, ObjectProperty, e).and_then(|o| resolve_pkg(o.value))).collect())
                .unwrap_or_default();
            Some((sm, overrides))
        };

        let sm_info = norm
            .properties
            .iter()
            .rev()
            .find_map(|comp| {
                cast!(Property, ObjectProperty, comp)
                    .filter(|_| comp.get_name() == "StaticMeshComponent")
                    .and_then(|obj| find_sm(obj.value))
            })
            .or_else(|| {
                norm.properties.iter().rev().find_map(|comp| {
                    cast!(Property, ObjectProperty, comp)
                        .filter(|_| comp.get_name() == "RootComponent")
                        .and_then(|obj| find_sm(obj.value))
                })
            })
            .or_else(|| {
                asset
                    .asset_data
                    .exports
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(idx, child)| {
                        if child.get_base_export().outer_index == package {
                            find_sm(PackageIndex::new(idx as i32 + 1))
                        } else {
                            None
                        }
                    })
            });

        let (path, override_mats) = match sm_info {
            Some((val, ov)) => (resolve_pkg(val), ov),
            None => (None, Vec::new()),
        };

        // Resolve transform export; default to the actor export itself if omitted (e.g. at origin)
        let mut transform = export;
        for prop in norm.properties.iter().rev() {
            match prop.get_name().get_owned_content().as_str() {
                LOCATION | ROTATION | SCALE => {
                    transform = export;
                    break;
                }
                "RootComponent" => {
                    if let Property::ObjectProperty(obj) = prop {
                        if obj.value.is_export() {
                            transform = obj.value.index as usize - 1;
                            break;
                        }
                    }
                }
                _ => continue,
            }
        }

        Ok((
            path,
            Self {
                export,
                transform,
                name,
                display,
                class,
                override_mats,
            },
        ))
    }

    /// gets all exports related to the given actor
    fn get_actor_exports(&self, asset: &super::Asset, offset: usize) -> Vec<super::Export> {
        let level_actors = get_actors(asset);
        // UE 4.8-4.13 lacks EDL dependency lists, so match child exports via outer_index too
        let mut child_indexes: Vec<PackageIndex> = asset
            .asset_data
            .exports
            .iter()
            .enumerate()
            .filter_map(|(i, ex)| {
                let pkg = PackageIndex::new(i as i32 + 1);
                if ex.get_base_export().outer_index == self.index() && !level_actors.contains(&pkg) {
                    Some(pkg)
                } else {
                    None
                }
            })
            .collect();

        for dep in &asset.asset_data.exports[self.export]
            .get_base_export()
            .create_before_serialization_dependencies
        {
            if dep.is_export() && !level_actors.contains(dep) && !child_indexes.contains(dep) {
                child_indexes.push(*dep);
            }
        }

        // add the top-level actor reference
        child_indexes.insert(0, self.index());

        // get all the exports from those indexes
        let mut children: Vec<_> = child_indexes
            .iter()
            .filter_map(|index| asset.get_export(*index))
            .cloned()
            .collect();

        let package_offset = (offset + 1) as i32;

        // update export references to what they will be once added
        for (i, child_index) in child_indexes.into_iter().enumerate() {
            for child in children.iter_mut() {
                on_export_refs(child, |index| {
                    if index == &child_index {
                        index.index = package_offset + i as i32;
                    }
                });
            }
        }

        children
    }
}

/// gets all actor exports within a map (all exports direct children of PersistentLevel)
pub fn get_actors(asset: &Asset) -> Vec<PackageIndex> {
    if let Some(level) = asset
        .asset_data
        .exports
        .iter()
        .find_map(|ex| cast!(Export, LevelExport, ex))
    {
        return level
            .actors
            .iter()
            .filter(|index| index.is_export())
            .copied()
            .collect();
    }

    // Fallback if Level parsed as a NormalExport in older UE4 versions
    if let Some(norm) = asset
        .asset_data
        .exports
        .iter()
        .find(|ex| {
            ex.get_base_export().object_name == "PersistentLevel"
                || asset
                    .get_import(ex.get_base_export().class_index)
                    .map(|imp| imp.object_name == "Level")
                    .unwrap_or(false)
        })
        .and_then(Export::get_normal_export)
    {
        if let Some(actors) = norm
            .properties
            .iter()
            .find(|prop| prop.get_name() == "Actors")
            .and_then(|prop| cast!(Property, ArrayProperty, prop))
        {
            return actors
                .value
                .iter()
                .filter_map(|prop| cast!(Property, ObjectProperty, prop))
                .map(|obj| obj.value)
                .filter(|index| index.is_export())
                .collect();
        }
    }

    // Final fallback: all top-level exports whose outer is PersistentLevel
    if let Some((level_idx, _)) = asset
        .asset_data
        .exports
        .iter()
        .enumerate()
        .find(|(_, ex)| ex.get_base_export().object_name == "PersistentLevel")
    {
        let level_pkg = PackageIndex::new(level_idx as i32 + 1);
        return asset
            .asset_data
            .exports
            .iter()
            .enumerate()
            .filter_map(|(i, ex)| {
                (ex.get_base_export().outer_index == level_pkg)
                    .then_some(PackageIndex::new(i as i32 + 1))
            })
            .collect();
    }

    Vec::new()
}

/// creates and assigns a unique name
fn give_unique_name(orig: &mut FName, asset: &mut Asset) {
    // for the cases where the number is unnecessary
    let mut name = orig.get_owned_content();
    if asset.search_name_reference(&name).is_none() {
        *orig = asset.add_fname(&name);
        return;
    }

    let mut id: u16 = match name.rfind(|ch: char| ch.to_digit(10).is_none()) {
        Some(index) if index != name.len() - 1 => {
            name.drain(index + 1..).collect::<String>().parse().unwrap()
        }
        _ => 1,
    };

    while asset
        .search_name_reference(&format!("{}{}", &name, id))
        .is_some()
    {
        id += 1;
    }

    *orig = asset.add_fname(&(name + &id.to_string()));
}

/// on all possible export references
fn on_export_refs(export: &mut super::Export, mut func: impl FnMut(&mut PackageIndex)) {
    if let Some(norm) = export.get_normal_export_mut() {
        for prop in norm.properties.iter_mut() {
            on_prop_refs(prop, &mut func);
        }
    }

    let export = export.get_base_export_mut();
    export
        .create_before_create_dependencies
        .iter_mut()
        .for_each(&mut func);
    export
        .create_before_serialization_dependencies
        .iter_mut()
        .for_each(&mut func);
    export
        .serialization_before_create_dependencies
        .iter_mut()
        .for_each(&mut func);
    func(&mut export.outer_index);
}

fn on_props(prop: &mut Property, func: &mut impl FnMut(&mut Property)) {
    match prop {
        Property::ArrayProperty(arr) => {
            for entry in arr.value.iter_mut() {
                on_props(entry, func);
            }
        }
        Property::MapProperty(map) => {
            for val in map.value.values_mut() {
                on_props(val, func);
            }
        }
        Property::SetProperty(set) => {
            for entry in set.value.value.iter_mut() {
                on_props(entry, func);
            }
            for entry in set.removed_items.value.iter_mut() {
                on_props(entry, func);
            }
        }
        Property::StructProperty(struc) => {
            for entry in struc.value.iter_mut() {
                on_props(entry, func);
            }
        }
        prop => func(prop),
    }
}

/// on any possible references stashed away in properties
fn on_prop_refs(prop: &mut Property, func: &mut impl FnMut(&mut PackageIndex)) {
    on_props(prop, &mut |prop| match prop {
        Property::ObjectProperty(obj) => {
            func(&mut obj.value);
        }
        Property::DelegateProperty(del) => func(&mut del.value.object),
        Property::MulticastDelegateProperty(del) => {
            for delegate in del.value.iter_mut() {
                func(&mut delegate.object)
            }
        }
        Property::MulticastSparseDelegateProperty(del) => {
            for delegate in del.value.iter_mut() {
                func(&mut delegate.object)
            }
        }
        Property::MulticastInlineDelegateProperty(del) => {
            for delegate in del.value.iter_mut() {
                func(&mut delegate.object)
            }
        }
        _ => (),
    });
}
