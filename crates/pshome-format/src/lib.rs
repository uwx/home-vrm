//! PlayStation Home asset formats.
//!
//! Verified against the retail corpus and the HomeHDK 1.86 art sources.
//! Every layout constant here was derived empirically and is asserted at
//! parse time; see `skn` for the derivation notes.

pub mod alpha;
pub mod agf;
pub mod avatar;
pub mod bar;
pub mod builtin;
pub mod body;
pub mod catalogue;
pub mod dds;
pub mod depot;
pub mod export;
pub mod eyes;
pub mod face;
pub mod face_eval;
pub mod face_eval_data;
pub mod gltf;
pub mod material;
pub mod mdl;
pub mod object;
pub mod paint;
pub mod outfit;
pub mod png;
pub mod pose;
pub mod rig;
pub mod shared;
pub mod skin;
pub mod skn;
pub mod source;
pub mod tpose;
pub mod vrm;

pub use mdl::{Element, Material, Mdl, MdlError, Stream};
pub use pose::{BoneWorld, Pose};
pub use rig::{Gender, Rig, RigBone};
pub use skn::{BoneXform, Skeleton, SknError};
