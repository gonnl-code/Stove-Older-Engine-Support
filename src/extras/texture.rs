use super::*;
use unreal_asset::{
    engine_version::EngineVersion,
    exports::{ExportBaseTrait, ExportNormalTrait},
    reader::archive_trait::ArchiveTrait,
};

#[test]
fn parse_tex() -> Result<(), unreal_asset::error::Error> {
    let parse = |asset, exp, bulk: Option<_>, name, version| {
        let (_, x, y, rgba) = get_tex_info(
            unreal_asset::Asset::new(
                io::Cursor::new(asset),
                Some(io::Cursor::new(exp)),
                version,
                None,
            )?,
            bulk.map(io::Cursor::new),
        )?;
        let mut image = png::Encoder::new(std::fs::File::create(format!("{name}.png"))?, x, y);
        image.set_color(png::ColorType::Rgba);
        image.set_depth(png::BitDepth::Eight);
        image
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
        Ok::<_, unreal_asset::error::Error>(())
    };
    parse(
        include_bytes!("tests/Basic_SplitRGB.uasset").as_slice(),
        include_bytes!("tests/Basic_SplitRGB.uexp").as_slice(),
        Some(include_bytes!("tests/Basic_SplitRGB.ubulk").as_slice()),
        "Basic_SplitRGB",
        EngineVersion::VER_UE4_25,
    )?;
    parse(
        include_bytes!("tests/moon0023.uasset").as_slice(),
        include_bytes!("tests/moon0023.uexp").as_slice(),
        None,
        "moon",
        EngineVersion::VER_UE5_1,
    )?;
    Ok(())
}

pub fn get_mat_alpha_mode<C: io::Read + io::Seek>(
    mat: &unreal_asset::Asset<C>,
) -> Option<bevy::prelude::AlphaMode> {
    use unreal_asset::{cast, properties::Property, properties::PropertyDataTrait};
    let parse_blend = |prop: &Property| -> Option<bevy::prelude::AlphaMode> {
        let s = match prop {
            Property::ByteProperty(b) => match &b.value {
                unreal_asset::properties::int_property::BytePropertyValue::Byte(v) => v.to_string(),
                unreal_asset::properties::int_property::BytePropertyValue::FName(n) => n.get_owned_content(),
            },
            Property::EnumProperty(e) => e
                .value
                .as_ref()
                .map(|n| n.get_owned_content())
                .unwrap_or_default(),
            _ => return None,
        };
        if s.contains("Masked") || s == "1" {
            Some(bevy::prelude::AlphaMode::Mask(0.33))
        } else if s.contains("Translucent") || s.contains("Additive") || s.contains("Modulate") || s == "2" || s == "3" || s == "4" {
            Some(bevy::prelude::AlphaMode::Blend)
        } else if s.contains("Opaque") || s == "0" {
            Some(bevy::prelude::AlphaMode::Opaque)
        } else {
            None
        }
    };

    for ex in &mat.asset_data.exports {
        let Some(norm) = ex.get_normal_export() else { continue };
        // Check MaterialInstanceConstant BasePropertyOverrides first
        if let Some(overrides) = norm
            .properties
            .iter()
            .find(|p| p.get_name() == "BasePropertyOverrides")
            .and_then(|p| cast!(Property, StructProperty, p))
        {
            let overridden = overrides
                .value
                .iter()
                .find(|p| p.get_name() == "bOverride_BlendMode")
                .and_then(|p| cast!(Property, BoolProperty, p))
                .map(|b| b.value)
                .unwrap_or(false);
            if overridden {
                if let Some(bm) = overrides.value.iter().find(|p| p.get_name() == "BlendMode") {
                    if let Some(mode) = parse_blend(bm) {
                        return Some(mode);
                    }
                }
            }
        }
        // Check Material BlendMode
        if let Some(bm) = norm.properties.iter().find(|p| p.get_name() == "BlendMode") {
            if let Some(mode) = parse_blend(bm) {
                return Some(mode);
            }
        }
    }
    None
}

pub fn get_mat_tint<C: io::Read + io::Seek>(
    mat: &unreal_asset::Asset<C>,
) -> Option<bevy::prelude::LinearRgba> {
    use unreal_asset::{cast, properties::Property, properties::PropertyDataTrait};
    for ex in &mat.asset_data.exports {
        let Some(norm) = ex.get_normal_export() else { continue };
        let Some(arr) = norm
            .properties
            .iter()
            .find(|p| p.get_name() == "VectorParameterValues")
            .and_then(|p| cast!(Property, ArrayProperty, p))
        else {
            continue;
        };
        for entry in &arr.value {
            let Some(struc) = cast!(Property, StructProperty, entry) else { continue };
            let param_name = struc
                .value
                .iter()
                .find(|p| p.get_name() == "ParameterName")
                .and_then(|p| cast!(Property, NameProperty, p))
                .map(|n| n.value.get_owned_content().to_ascii_lowercase())
                .unwrap_or_default();
            let Some(col) = struc
                .value
                .iter()
                .find(|p| p.get_name() == "ParameterValue")
                .and_then(|p| cast!(Property, LinearColorProperty, p))
            else {
                continue;
            };
            let rgba = bevy::prelude::LinearRgba::new(
                col.color.r.0.clamp(0.0, 1.0),
                col.color.g.0.clamp(0.0, 1.0),
                col.color.b.0.clamp(0.0, 1.0),
                1.0,
            );
            let is_non_color = param_name.contains("rough")
                || (param_name.contains("metal") && !param_name.contains("color"))
                || param_name.contains("spec")
                || param_name.contains("norm")
                || param_name.contains("bump")
                || param_name.contains("uv")
                || param_name.contains("tile")
                || param_name.contains("scale")
                || param_name.contains("offset")
                || param_name.contains("emissive");
            if param_name.contains("base")
                || param_name.contains("diff")
                || param_name.contains("color")
                || param_name.contains("tint")
                || param_name.contains("albedo")
            {
                return Some(rgba);
            }
            if !is_non_color && (rgba.red < 0.99 || rgba.green < 0.99 || rgba.blue < 0.99) {
                return Some(rgba);
            }
        }
    }
    // Also check Material expression exports (MaterialExpressionVectorParameter / Constant3Vector)
    for ex in &mat.asset_data.exports {
        let Some(norm) = ex.get_normal_export() else { continue };
        let class_name = mat
            .get_import(norm.base_export.class_index)
            .map(|imp| imp.object_name.get_owned_content())
            .unwrap_or_default();
        if class_name == "MaterialExpressionVectorParameter" {
            let param_name = norm
                .properties
                .iter()
                .find(|p| p.get_name() == "ParameterName")
                .and_then(|p| cast!(Property, NameProperty, p))
                .map(|n| n.value.get_owned_content().to_ascii_lowercase())
                .unwrap_or_default();
            if param_name.contains("rough")
                || param_name.contains("metal")
                || param_name.contains("spec")
                || param_name.contains("norm")
                || param_name.contains("emissive")
            {
                continue;
            }
            if let Some(col) = norm
                .properties
                .iter()
                .find(|p| p.get_name() == "DefaultValue")
                .and_then(|p| cast!(Property, LinearColorProperty, p))
            {
                let rgba = bevy::prelude::LinearRgba::new(
                    col.color.r.0.clamp(0.0, 1.0),
                    col.color.g.0.clamp(0.0, 1.0),
                    col.color.b.0.clamp(0.0, 1.0),
                    1.0,
                );
                if rgba.red < 0.99 || rgba.green < 0.99 || rgba.blue < 0.99 {
                    return Some(rgba);
                }
            }
        } else if class_name == "MaterialExpressionConstant3Vector" {
            if let Some(col) = norm
                .properties
                .iter()
                .find(|p| p.get_name() == "Constant")
                .and_then(|p| cast!(Property, LinearColorProperty, p))
            {
                let rgba = bevy::prelude::LinearRgba::new(
                    col.color.r.0.clamp(0.0, 1.0),
                    col.color.g.0.clamp(0.0, 1.0),
                    col.color.b.0.clamp(0.0, 1.0),
                    1.0,
                );
                if rgba.red < 0.99 || rgba.green < 0.99 || rgba.blue < 0.99 {
                    return Some(rgba);
                }
            }
        }
    }
    None
}

pub fn get_mask_tex_paths<C: io::Read + io::Seek>(mat: &unreal_asset::Asset<C>) -> Vec<String> {
    use unreal_asset::{cast, properties::Property, properties::PropertyDataTrait, types::PackageIndexTrait};
    let resolve_pkg = |idx: unreal_asset::types::PackageIndex| -> Option<String> {
        let mut pkg = mat.get_import(idx)?;
        while pkg.outer_index.is_import() {
            pkg = mat.get_import(pkg.outer_index)?;
        }
        let base = pkg.object_name.get_owned_content();
        let num = pkg.object_name.get_number();
        let name = if num > 0 { format!("{}_{}", base, num - 1) } else { base };
        (!name.starts_with("/Engine/")).then_some(name)
    };
    let mut masks = Vec::new();
    for ex in &mat.asset_data.exports {
        let Some(norm) = ex.get_normal_export() else { continue };
        let Some(arr) = norm
            .properties
            .iter()
            .find(|p| p.get_name() == "TextureParameterValues")
            .and_then(|p| cast!(Property, ArrayProperty, p))
        else {
            continue;
        };
        for entry in &arr.value {
            let Some(struc) = cast!(Property, StructProperty, entry) else { continue };
            let pname = struc
                .value
                .iter()
                .find(|p| p.get_name() == "ParameterName")
                .and_then(|p| cast!(Property, NameProperty, p))
                .map(|n| n.value.get_owned_content().to_ascii_lowercase())
                .unwrap_or_default();
            if pname.contains("opac") || pname.contains("mask") || pname.contains("alpha") {
                if let Some(obj) = struc
                    .value
                    .iter()
                    .find(|p| p.get_name() == "ParameterValue")
                    .and_then(|p| cast!(Property, ObjectProperty, p))
                {
                    if let Some(pkg_path) = resolve_pkg(obj.value) {
                        if !masks.contains(&pkg_path) {
                            masks.push(pkg_path);
                        }
                    }
                }
            }
        }
    }
    masks
}

pub fn get_tex_paths<C: io::Read + io::Seek>(mat: unreal_asset::Asset<C>) -> Vec<String> {
    use unreal_asset::{cast, properties::Property, properties::PropertyDataTrait, types::PackageIndexTrait};
    let resolve_pkg = |idx: unreal_asset::types::PackageIndex| -> Option<String> {
        let mut pkg = mat.get_import(idx)?;
        while pkg.outer_index.is_import() {
            pkg = mat.get_import(pkg.outer_index)?;
        }
        let base = pkg.object_name.get_owned_content();
        let num = pkg.object_name.get_number();
        let name = if num > 0 { format!("{}_{}", base, num - 1) } else { base };
        (!name.starts_with("/Engine/")).then_some(name)
    };

    let mut all: Vec<String> = Vec::new();
    for ex in &mat.asset_data.exports {
        let Some(norm) = ex.get_normal_export() else { continue };
        let Some(arr) = norm
            .properties
            .iter()
            .find(|p| p.get_name() == "TextureParameterValues")
            .and_then(|p| cast!(Property, ArrayProperty, p))
        else {
            continue;
        };
        for entry in &arr.value {
            let Some(struc) = cast!(Property, StructProperty, entry) else { continue };
            let pname = struc
                .value
                .iter()
                .find(|p| p.get_name() == "ParameterName")
                .and_then(|p| cast!(Property, NameProperty, p))
                .map(|n| n.value.get_owned_content().to_ascii_lowercase())
                .unwrap_or_default();
            if let Some(obj) = struc
                .value
                .iter()
                .find(|p| p.get_name() == "ParameterValue")
                .and_then(|p| cast!(Property, ObjectProperty, p))
            {
                if let Some(pkg_path) = resolve_pkg(obj.value) {
                    if pname.contains("diff") || pname.contains("base") || pname.contains("albedo") || pname == "color" {
                        return vec![pkg_path];
                    }
                    if !all.contains(&pkg_path) {
                        all.push(pkg_path);
                    }
                }
            }
        }
    }
    for imp in &mat.imports {
        if imp.class_name == "Texture2D" || imp.class_name == "Texture" {
            if let Some(pkg_path) = resolve_pkg(imp.outer_index) {
                if !all.contains(&pkg_path) {
                    all.push(pkg_path);
                }
            }
        }
    }

    let is_non_diffuse = |p: &str| {
        let lower = p.to_ascii_lowercase();
        let file = lower.rsplit('/').next().unwrap_or(&lower);
        file.ends_with("_n")
            || file.ends_with("_b")
            || file.ends_with("_m")
            || file.ends_with("_r")
            || file.ends_with("_s")
            || file.ends_with("_h")
            || file.ends_with("_orm")
            || file.ends_with("_nrm")
            || file.contains("normal")
            || file.contains("bump")
            || file.contains("rough")
            || file.contains("mask")
            || file.contains("height")
            || file.contains("spec")
            || file.contains("ao")
    };

    let mut diffuse: Vec<String> = all.iter().filter(|p| !is_non_diffuse(p)).cloned().collect();
    if diffuse.is_empty() {
        diffuse = all;
    }

    diffuse.sort_by_key(|p| {
        let lower = p.to_ascii_lowercase();
        if lower.contains("pure_white")
            || lower.contains("white")
            || lower.contains("default")
            || lower.contains("flat")
            || lower.contains("blank")
        {
            2
        } else if lower.ends_with("_d")
            || lower.contains("_diff")
            || lower.contains("_dif")
            || lower.contains("albedo")
            || lower.contains("basecolor")
            || lower.ends_with("_bc")
            || lower.ends_with("_c")
            || lower.contains("color")
        {
            0
        } else {
            1
        }
    });
    diffuse
}

/// parses the extra data of the texture export to get data
pub fn get_tex_info<C: io::Read + io::Seek>(
    mut asset: unreal_asset::Asset<C>,
    bulk: Option<C>,
) -> Result<(bool, u32, u32, Vec<u8>), io::Error> {
    use io::Read;
    let engine = asset.get_engine_version();
    let object_version = asset.get_object_version();
    let bulk_data_start_offset = asset.bulk_data_start_offset;

    let extras = {
        let Some(tex) = asset.asset_data.exports.iter().find(|ex| {
            asset
                .get_import(ex.get_base_export().class_index)
                .map(|import| import.object_name == "Texture2D")
                .unwrap_or(false)
        }) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "failed to find texture export",
            ));
        };
        let Some(tex) = tex.get_normal_export() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "failed to cast texture data",
            ));
        };
        tex.extras.clone()
    };

    let mut data = io::Cursor::new(extras.as_slice());
    // if this isn't read it breaks
    data.read_i32::<LE>()?;
    // umodel impl only has one but the other may be in super::Serialize4
    StripDataFlags::read(&mut data)?;
    StripDataFlags::read(&mut data)?;
    // data isn't cooked
    if data.read_i32::<LE>()? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "texture is raw",
        ));
    }
    let format = asset.get_owned_name(data.read_i32::<LE>()?);
    // name number
    data.read_i32::<LE>()?;

    // skip offset
    match engine >= EngineVersion::VER_UE4_20 {
        true => data.read_u64::<LE>()?,
        false => data.read_u32::<LE>()? as u64,
    };

    if engine >= EngineVersion::VER_UE5_0 {
        data.set_position(data.position() + 16);
    }

    // x
    data.read_i32::<LE>()?;
    // y
    data.read_i32::<LE>()?;
    let packed = data.read_u32::<LE>()?;
    let mut pixel_format = match data.read_i32::<LE>()? {
        len if len.is_negative() => {
            let mut buf = Vec::with_capacity(-len as usize);
            for _ in 0..buf.capacity() {
                buf.push(data.read_u16::<LE>()?);
            }
            String::from_utf16(&buf).unwrap_or_default()
        }
        len => {
            let mut buf = vec![0; len as usize];
            data.read_exact(&mut buf)?;
            String::from_utf8(buf).unwrap_or_default()
        }
    };
    // remove the null byte
    pixel_format.pop();
    if packed & HAS_OPT_DATA == HAS_OPT_DATA {
        // extras
        data.read_u32::<LE>()?;
        // num mips in tail
        data.read_u32::<LE>()?;
    }
    // first mip
    data.read_i32::<LE>()?;
    // ignore len since we're just reading the first mip
    data.read_i32::<LE>()?;
    // data isn't cooked
    if engine < EngineVersion::VER_UE5_0 && data.read_i32::<LE>()? == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "mip is raw"));
    }
    let bulk = BulkData::new(
        &mut data,
        &mut asset.raw_reader,
        bulk,
        bulk_data_start_offset,
        engine,
    )?;
    // x
    let x = data.read_i32::<LE>()?;
    // y
    let y = data.read_i32::<LE>()?;
    if x <= 0 || y <= 0 || bulk.data.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid texture dimensions: {x}x{y}"),
        ));
    }
    let (x, y) = (x as usize, y as usize);
    // no need to read anything else
    let mut bgra = vec![0; x * y];
    macro_rules! run {
        ($func: ident) => {
            texture2ddecoder::$func(&bulk.data, x, y, &mut bgra)
        };
    }
    match format.as_str() {
        "PF_DXT1" => run!(decode_bc1),
        "PF_DXT5" => run!(decode_bc3),
        "PF_ASTC_4x4" => run!(decode_astc_4_4),
        "PF_ASTC_6x6" => run!(decode_astc_6_6),
        "PF_ASTC_8x8" => run!(decode_astc_8_8),
        "PF_ASTC_10x10" => run!(decode_astc_10_10),
        "PF_ASTC_12x12" => run!(decode_astc_12_12),
        "PF_BC4" => run!(decode_bc4),
        "PF_BC5" => run!(decode_bc5),
        "PF_BC7" => run!(decode_bc7),
        "PF_ETC1" => run!(decode_etc1),
        "PF_ETC2_RGB" => run!(decode_etc2_rgb),
        "PF_ETC2_RGBA" => run!(decode_etc2_rgba1),
        "PF_B8G8R8A8" | "PF_A8R8G8B8" => Ok(bgra = bulk
            .data
            .chunks_exact(4)
            .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
            .collect()),
        "PF_R8G8B8A8" => Ok(bgra = bulk
            .data
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[2], c[1], c[0], c[3]]))
            .collect()),
        "PF_G8" => Ok(bgra = bulk
            .data
            .into_iter()
            .map(|g| u32::from_le_bytes([g; 4]))
            .collect()),
        _ => Err("currently unsupported soz :p"),
    }
    .map_err(|e: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{format}: {e}")))?;
    Ok((
        matches!(format.as_str(), "PF_BC5"),
        x as u32,
        y as u32,
        bgra.into_iter().flat_map(u32::to_le_bytes).collect(),
    ))
}

const HAS_OPT_DATA: u32 = 1 << 30;
