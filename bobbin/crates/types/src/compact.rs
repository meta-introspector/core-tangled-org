use data_encoding::Encoding;
use jacquard_common::types::did::Did;

const PLC_PREFIX: &[u8; 8] = b"did:plc:";
const PLC_BASE32: Encoding = data_encoding_macro::new_encoding! {
    symbols: "abcdefghijklmnopqrstuvwxyz234567",
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PlcDid([u8; 15]);

impl PlcDid {
    pub fn pack(did: &str) -> Option<Self> {
        let suffix = did.as_bytes().strip_prefix(PLC_PREFIX)?;
        let suffix = <&[u8; 24]>::try_from(suffix).ok()?;
        let mut packed = [0; 15];
        PLC_BASE32.decode_mut(suffix, &mut packed).ok()?;
        Some(Self(packed))
    }
}

impl From<PlcDid> for Did {
    fn from(did: PlcDid) -> Self {
        let mut raw = [0; 32];
        raw[..PLC_PREFIX.len()].copy_from_slice(PLC_PREFIX);
        PLC_BASE32.encode_mut(&did.0, &mut raw[PLC_PREFIX.len()..]);
        Did::new_owned(str::from_utf8(&raw).unwrap()).expect("canonical PLC DID")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_only_canonical_plc_dids() {
        let raw = "did:plc:o5uxiy3imnzgcztuebrwcztf";
        let packed = PlcDid::pack(raw).unwrap();
        assert_eq!(&packed.0, b"witchcraft cafe");
        assert_eq!(Did::from(packed).as_str(), raw);
        for raw in [
            "did:web:example.com",
            "did:plc:abcd",
            "did:plc:ABCD234567efghijklmnopqr",
            "did:plc:abcd034567efghijklmnopqr",
        ] {
            assert!(PlcDid::pack(raw).is_none());
        }
    }
}
