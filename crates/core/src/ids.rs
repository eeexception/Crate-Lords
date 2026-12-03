//! Stable gameplay identifiers. They never depend on engine entity ids, so they can be
//! sent over a network, stored in a save file or replayed.

use serde::{Deserialize, Serialize};

macro_rules! id {
    ($name:ident, $inner:ty) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub $inner);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id!(PlayerId, u8);
id!(TeamId, u8);
id!(TankId, u16);
id!(ProjectileId, u32);
id!(DebrisId, u32);

pub const TANKS_PER_PLAYER: usize = 4;
