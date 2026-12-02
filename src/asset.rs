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
    asset.write_data(&mut File::create(&path)?, None)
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
