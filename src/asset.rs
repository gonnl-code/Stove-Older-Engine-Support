use std::{fs::File, io::BufReader, path::Path};

use unreal_asset::{engine_version::EngineVersion, error::Error, Asset};

/// creates an asset from the specified path and version
pub fn open(file: impl AsRef<Path>, version: EngineVersion) -> Result<super::Asset, Error> {
    Asset::new(
        super::Wrapper::File(BufReader::new(File::open(&file)?)),
        None,
        version,
        None,
    )
}

/// saves an asset's data to the specified path
pub fn save<C: std::io::Read + std::io::Seek>(
    asset: &mut Asset<C>,
    path: impl AsRef<Path>,
) -> Result<(), Error> {
    asset.rebuild_name_map();
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    asset.write_data(&mut file, None)?;
    let _ = fixup_ue4_header(&mut file, asset);
    Ok(())
}

fn fixup_ue4_header<C: std::io::Read + std::io::Seek>(
    file: &mut std::fs::File,
    asset: &Asset<C>,
) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    use unreal_asset::{cast, exports::ExportNormalTrait, properties::{Property, PropertyDataTrait}, types::PackageIndexTrait};
    let mut len_buf = [0u8; 4];
    let mut hdr_pos: u64 = 20;
    if asset.legacy_file_version <= -2 {
        hdr_pos += 4 + (asset.asset_data.summary.custom_versions.len() as u64) * 20;
    }
    file.seek(SeekFrom::Start(hdr_pos))?;
    file.read_exact(&mut len_buf)?;
    let header_end = i32::from_le_bytes(len_buf) as u64;

    let mut pos = hdr_pos + 4;
    file.seek(SeekFrom::Start(pos))?;
    file.read_exact(&mut len_buf)?;
    let str_len = i32::from_le_bytes(len_buf);
    pos += 4 + if str_len < 0 { (-str_len as u64) * 2 } else { str_len as u64 } + 12;

    if asset.asset_data.object_version >= unreal_asset::object_version::ObjectVersion::VER_UE4_SERIALIZE_TEXT_IN_PACKAGES {
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut len_buf)?;
        if i32::from_le_bytes(len_buf) == 0 {
            file.seek(SeekFrom::Start(pos + 4))?;
            file.write_all(&0i32.to_le_bytes())?;
        }
        pos += 8;
    }
    let dep_off_pos = pos + 16;
    pos += 20;
    if asset.asset_data.object_version >= unreal_asset::object_version::ObjectVersion::VER_UE4_ADD_STRING_ASSET_REFERENCES_MAP {
        pos += 8;
    }
    if asset.asset_data.object_version >= unreal_asset::object_version::ObjectVersion::VER_UE4_ADDED_SEARCHABLE_NAMES {
        file.seek(SeekFrom::Start(pos))?;
        file.write_all(&0i32.to_le_bytes())?;
        pos += 4;
    }
    file.seek(SeekFrom::Start(pos))?;
    file.write_all(&0i32.to_le_bytes())?;

    file.seek(SeekFrom::Start(dep_off_pos))?;
    file.read_exact(&mut len_buf)?;
    let depends_offset = i32::from_le_bytes(len_buf);
    if depends_offset > 0 {
        let num_exports = asset.asset_data.exports.len();
        file.seek(SeekFrom::Start(depends_offset as u64))?;
        let mut deps_table: Vec<Vec<i32>> = Vec::with_capacity(num_exports);
        for _ in 0..num_exports {
            file.read_exact(&mut len_buf)?;
            let cnt = i32::from_le_bytes(len_buf).max(0) as usize;
            let mut row = Vec::with_capacity(cnt);
            for _ in 0..cnt {
                file.read_exact(&mut len_buf)?;
                row.push(i32::from_le_bytes(len_buf));
            }
            deps_table.push(row);
        }
        let mut changed = false;
        for (exp_idx, ex) in asset.asset_data.exports.iter().enumerate() {
            if let Some(norm) = ex.get_normal_export() {
                if let Some(arr) = norm.properties.iter().find(|p| p.get_name() == "OverrideMaterials").and_then(|p| cast!(Property, ArrayProperty, p)) {
                    for elem in &arr.value {
                        if let Some(obj) = cast!(Property, ObjectProperty, elem) {
                            if obj.value.is_import() && !deps_table[exp_idx].contains(&obj.value.index) {
                                deps_table[exp_idx].push(obj.value.index);
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        if changed {
            let end_pos = file.seek(SeekFrom::End(-4))?;
            for row in &deps_table {
                file.write_all(&(row.len() as i32).to_le_bytes())?;
                for &d in row { file.write_all(&d.to_le_bytes())?; }
            }
            let new_bulk_offset = file.stream_position()?;
            file.write_all(&[0xc1, 0x83, 0x2a, 0x9e])?;
            file.seek(SeekFrom::Start(dep_off_pos))?;
            file.write_all(&(end_pos as i32).to_le_bytes())?;
            file.seek(SeekFrom::Start(hdr_pos))?;
            file.write_all(&(new_bulk_offset as i32).to_le_bytes())?;
            if header_end >= 8 {
                file.seek(SeekFrom::Start(header_end - 8))?;
                file.write_all(&(new_bulk_offset as i64).to_le_bytes())?;
            }
        }
    }
    // Also register any new Package imports in SoftPackageReferenceList so UE 4.12 loads unreferenced pak materials
    if asset.asset_data.object_version >= unreal_asset::object_version::ObjectVersion::VER_UE4_ADD_STRING_ASSET_REFERENCES_MAP {
        let soft_cnt_pos = dep_off_pos + 4;
        file.seek(SeekFrom::Start(soft_cnt_pos))?;
        file.read_exact(&mut len_buf)?;
        let soft_cnt = i32::from_le_bytes(len_buf);
        file.read_exact(&mut len_buf)?;
        let soft_off = i32::from_le_bytes(len_buf);
        if soft_off > 0 && soft_cnt >= 0 {
            file.seek(SeekFrom::Start(soft_off as u64))?;
            let mut refs: Vec<String> = Vec::with_capacity(soft_cnt as usize);
            for _ in 0..soft_cnt {
                file.read_exact(&mut len_buf)?;
                let sl = i32::from_le_bytes(len_buf);
                if sl > 0 {
                    let mut buf = vec![0u8; sl as usize];
                    file.read_exact(&mut buf)?;
                    refs.push(String::from_utf8_lossy(&buf[..buf.len().saturating_sub(1)]).to_string());
                } else if sl < 0 {
                    let mut buf = vec![0u16; (-sl) as usize];
                    for u in &mut buf {
                        let mut b2 = [0u8; 2];
                        file.read_exact(&mut b2)?;
                        *u = u16::from_le_bytes(b2);
                    }
                    refs.push(String::from_utf16_lossy(&buf[..buf.len().saturating_sub(1)]));
                }
            }
            let mut soft_changed = false;
            for imp in &asset.imports {
                if imp.class_name.get_owned_content() == "Package" && !imp.outer_index.is_import() {
                    let pkg = imp.object_name.get_owned_content();
                    if pkg.starts_with("/Game/") && !refs.iter().any(|r| r.eq_ignore_ascii_case(&pkg)) {
                        refs.push(pkg);
                        soft_changed = true;
                    }
                }
            }
            if soft_changed {
                let end_pos = file.seek(SeekFrom::End(-4))?;
                for r in &refs {
                    let bytes = r.as_bytes();
                    file.write_all(&((bytes.len() + 1) as i32).to_le_bytes())?;
                    file.write_all(bytes)?;
                    file.write_all(&[0u8])?;
                }
                let new_bulk = file.stream_position()?;
                file.write_all(&[0xc1, 0x83, 0x2a, 0x9e])?;
                file.seek(SeekFrom::Start(soft_cnt_pos))?;
                file.write_all(&(refs.len() as i32).to_le_bytes())?;
                file.write_all(&(end_pos as i32).to_le_bytes())?;
                file.seek(SeekFrom::Start(hdr_pos))?;
                file.write_all(&(new_bulk as i32).to_le_bytes())?;
                if header_end >= 8 {
                    file.seek(SeekFrom::Start(header_end - 8))?;
                    file.write_all(&(new_bulk as i64).to_le_bytes())?;
                }
            }
        }
    }
    if false {
        if false {
        }
    }
    Ok(())
}

#[test]
fn path_with_mount() {
    let game = "Lava";
    let path = "/Theme04_Wasteland/Mesh/SM_TH04_Asphalt_Piece_D";
    let mount = "../../../Lava/Plugins/Objects/Theme_Sets/Theme04_Wasteland/Content/Mesh/";
    let file = "SM_TH04_Asphalt_Piece_D.uasset";
    let path = match path.split('/').nth(1) {
        Some("Game") => path.replace("/Game", &format!("{}/Content", game)),
        Some("Engine") => path.replace("/Engine/", "Engine/Content/"),
        Some(plugin) => path.replace(&format!("/{plugin}/"), &format!("{plugin}/Content/")),
        _ => path.into(),
    };
    assert_eq!(
        path,
        "Theme04_Wasteland/Content/Mesh/SM_TH04_Asphalt_Piece_D"
    );
    assert!((mount.to_owned() + file).ends_with(&(path + ".uasset")));
}

pub fn get<T>(
    content: &super::Content,
    cache: Option<&std::path::Path>,
    path: &str,
    version: unreal_asset::engine_version::EngineVersion,
    func: impl Fn(
        unreal_asset::Asset<super::Wrapper>,
        Option<super::Wrapper>,
    ) -> Result<T, unreal_asset::error::Error>,
) -> Option<T> {
    let path = match path.split('/').nth(1) {
        Some("Game") => path.replace("/Game", &format!("{}/Content", content.game)),
        Some("Engine") => path.replace("/Engine/", "Engine/Content/"),
        Some(plugin) => path.replace(&format!("/{plugin}/"), &format!("{plugin}/Content/")),
        _ => path.into(),
    };
    let loose = content.folder.join(&path);
    let mesh = loose.with_extension("uasset");
    if mesh.exists() {
        if let Ok(asset) = open(mesh, version).and_then(|asset| func(asset, None)) {
            return Some(asset);
        }
    }
    for (pak_file, pak) in content.paks.iter() {
        if let Ok(asset) = read(pak, pak_file, cache, &path, version, &func) {
            return Some(asset);
        }
    }
    None
}

fn read<T>(
    pak: &repak::PakReader,
    pak_file: &std::path::Path,
    cache: Option<&std::path::Path>,
    path: &str,
    version: unreal_asset::engine_version::EngineVersion,
    func: impl Fn(
        unreal_asset::Asset<super::Wrapper>,
        Option<super::Wrapper>,
    ) -> Result<T, unreal_asset::error::Error>,
) -> Result<T, unreal_asset::error::Error> {
    let mut path: String = path.into();
    let mesh_lower = (path.clone() + ".uasset")
        .replace('\\', "/")
        .to_ascii_lowercase()
        .replace("//", "/");
    let content_suffix = mesh_lower
        .find("/content/")
        .map(|i| mesh_lower[i..].to_string())
        .unwrap_or_else(|| format!("/{mesh_lower}"));
    let mount = pak.mount_point().replace('\\', "/");
    let files = pak.files();
    let file_suffix = mesh_lower
        .rsplit('/')
        .next()
        .map(|f| format!("/{f}"))
        .unwrap_or_else(|| format!("/{mesh_lower}"));
    let Some(file) = files
        .iter()
        .find(|file| {
            let f_norm = file.replace('\\', "/").to_ascii_lowercase();
            let full = format!("{mount}/{f_norm}").replace("//", "/");
            full.ends_with(&mesh_lower)
                || f_norm.ends_with(&mesh_lower)
                || full.ends_with(&content_suffix)
                || format!("/{f_norm}").ends_with(&content_suffix)
        })
        .or_else(|| {
            files.iter().find(|file| {
                let f_norm = format!("/{}", file.replace('\\', "/").to_ascii_lowercase());
                f_norm.ends_with(&file_suffix)
            })
        })
        .cloned()
    else {
        return Err(Error::NoData("asset not found in pak".into()));
    };
    path = file.trim_end_matches(".uasset").into();
    let mesh = path.clone() + ".uasset";
    let cached = |path: &str| cache.unwrap().join(path.trim_start_matches('/'));
    let pak_file = &mut std::io::BufReader::new(std::fs::File::open(pak_file)?);
    match cache {
        Some(_)
            if cached(&mesh).metadata().map(|m| m.len() > 0).unwrap_or(false)
                || (std::fs::create_dir_all(cached(&path).parent().unwrap()).is_ok()
                    && std::fs::File::create(cached(&mesh))
                        .and_then(|mut out| {
                            pak.read_file(&mesh, pak_file, &mut out)
                                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
                        })
                        .inspect_err(|_| {
                            let _ = std::fs::remove_file(cached(&mesh));
                        })
                        .is_ok()) =>
        {
            func(
                unreal_asset::Asset::new(
                    super::Wrapper::File(std::io::BufReader::new(std::fs::File::open(cached(
                        &mesh,
                    ))?)),
                    None,
                    version,
                    None,
                )?,
                None,
            )
        }
        // if the cache cannot be created fall back to storing in memory
        _ => func(
            unreal_asset::Asset::new(
                super::Wrapper::Bytes(std::io::Cursor::new(pak.get(&mesh, pak_file).map_err(

                    |e| {
                        unreal_asset::error::Error::no_data(match e {
                            repak::Error::Oodle => "oodle paks are unsupported atm".to_string(),
                            e => format!("error reading pak: {e}"),
                        })
                    },
                )?)),
                None,
                version,
                None,
            )?,
            None,
        ),
    }
}
