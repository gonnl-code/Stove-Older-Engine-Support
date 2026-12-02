mod mesh;
mod texture;

use std::io;

use byteorder::{ReadBytesExt, LE};
pub use mesh::*;
pub use texture::*;
use unreal_asset::engine_version::EngineVersion;

#[derive(Default)]
struct StripDataFlags {
    pub global: u8,
    pub class: u8,
}

impl StripDataFlags {
    fn read(data: &mut io::Cursor<&[u8]>) -> Result<Self, io::Error> {
        Ok(Self {
            global: data.read_u8()?,
            class: data.read_u8()?,
        })
    }

    fn editor_data_stripped(&self) -> bool {
        (self.global & 1) != 0
    }

    fn data_stripped_for_server(&self) -> bool {
        (self.global & 2) != 0
    }

    fn class_data_stripped(&self, flag: u8) -> bool {
        (self.class & flag) != 0
    }
}

struct BulkData {
    data: Vec<u8>,
}

impl BulkData {
    fn new<R1: io::Read + io::Seek, R2: io::Read + io::Seek>(
        data: &mut io::Cursor<&[u8]>,
        asset_reader: &mut R1,
        mut bulk: Option<R2>,
        data_offset: i64,
        engine: EngineVersion,
    ) -> io::Result<Self> {
        use io::Read;
        // bulk data flags
        let mut flags = BulkDataFlags::from_bits_truncate(data.read_u32::<LE>()?);
        let raw_len = match flags.intersects(BulkDataFlags::Size64Bit) {
            true => data.read_i64::<LE>()?,
            false => data.read_i32::<LE>()? as i64,
        };
        if raw_len < 0 || raw_len > 256 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid bulk data length: {raw_len}"),
            ));
        }
        let len = raw_len as usize;
        // size on disk
        match flags.intersects(BulkDataFlags::Size64Bit) {
            true => data.read_u64::<LE>()?,
            false => data.read_u32::<LE>()? as u64,
        };
        // Cooked assets strip ObjectVersion (0), so check EngineVersion >= 4.12 for 64-bit offsets
        let mut file_offset = if engine >= EngineVersion::VER_UE4_12 {
            data.read_i64::<LE>()?
        } else {
            data.read_i32::<LE>()? as i64
        };
        if !flags.intersects(BulkDataFlags::NoOffsetFixUp) {
            file_offset += data_offset;
        }
        if flags.intersects(BulkDataFlags::BadDataVersion) {
            data.read_i16::<LE>()?;
            flags &= !BulkDataFlags::BadDataVersion;
        }
        let mut buf = vec![0; len];
        match flags {
            flags if len == 0 || flags.intersects(BulkDataFlags::Unused) => (),
            flags if flags.intersects(BulkDataFlags::ForceInlinePayload) => {
                data.read_exact(&mut buf)?;
            }
            flags
                if flags.intersects(
                    BulkDataFlags::OptionalPayload | BulkDataFlags::PayloadInSeperateFile,
                ) =>
            {
                let Some(bulk) = bulk.as_mut() else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "texture is raw",
                    ));
                };
                bulk.seek(io::SeekFrom::Start(file_offset as u64))?;
                bulk.read_exact(&mut buf)?;
            }
            flags if flags.intersects(BulkDataFlags::PayloadAtEndOfFile) => {
                asset_reader.seek(io::SeekFrom::Start(file_offset as u64))?;
                asset_reader.read_exact(&mut buf)?;
            }
            _ => (),
        }
        Ok(Self { data: buf })
    }
}

bitflags::bitflags! {
    struct BulkDataFlags: u32 {
        const PayloadAtEndOfFile = 0x0001;
        const CompressedZlib = 0x0002;
        const Unused = 0x0020;
        const ForceInlinePayload = 0x0040;
        const PayloadInSeperateFile = 0x0100;
        const SerializeCompressedBitWindow = 0x0200;
        const OptionalPayload = 0x0800;
        const Size64Bit = 0x2000;
        const BadDataVersion = 0x8000;
        const NoOffsetFixUp = 0x10000;
    }
}
