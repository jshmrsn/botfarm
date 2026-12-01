//! A small, validated wardrobe shared by the authoritative simulation and both render targets.
use crate::{CharacterBodySelections, CompositeAnimationSelection};
use serde::{Deserialize, Serialize};

macro_rules! options {
    ($name:ident { $($variant:ident => $key:literal),+ }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename=$key)] $variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn key(self) -> &'static str { match self { $(Self::$variant => $key),+ } }
        }
    };
}

options!(Skin { Light=>"light", Amber=>"amber", Olive=>"olive", Bronze=>"bronze", Brown=>"brown", Dark=>"black" });
options!(Hair { Crop=>"crop", Sweep=>"sweep", Bun=>"bun", Curls=>"curls", Bald=>"bald" });
options!(HairColor { Black=>"black", Chestnut=>"chestnut", Blonde=>"blonde", Ash=>"ash", Sandy=>"sandy", Gray=>"gray", White=>"white", Rose=>"rose" });
options!(Eyes { Brown=>"brown", Hazel=>"hazel", Blue=>"blue", Green=>"green" });
options!(Frame { Compact=>"compact", Regular=>"regular", Broad=>"broad" });
options!(Stature { Short=>"short", Medium=>"medium", Tall=>"tall" });
options!(Outfit { Overalls=>"overalls", Apron=>"apron", Jacket=>"jacket" });
options!(Dye { Wheat=>"wheat", Sage=>"sage", Indigo=>"indigo", Clay=>"clay", Berry=>"berry", Seafoam=>"seafoam" });
options!(Headwear { None=>"none", Straw=>"straw", Scarf=>"scarf" });

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Deserialize, Serialize)]
pub struct Wardrobe {
    pub frame: Frame,
    pub stature: Stature,
    pub outfit: Outfit,
    pub dye: Dye,
    pub headwear: Headwear,
}
impl Default for Wardrobe {
    fn default() -> Self {
        Self {
            frame: Frame::Regular,
            stature: Stature::Medium,
            outfit: Outfit::Overalls,
            dye: Dye::Wheat,
            headwear: Headwear::None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
pub struct FarmerLook {
    pub skin: Skin,
    pub hair: Hair,
    pub color: HairColor,
    pub eyes: Eyes,
    pub wardrobe: Wardrobe,
}
impl FarmerLook {
    pub fn from_body(body: &CharacterBodySelections) -> Self {
        let hair = body.hair.as_ref();
        Self {
            skin: Skin::ALL
                .iter()
                .copied()
                .find(|c| c.key() == body.skin_color)
                .unwrap_or(Skin::Light),
            hair: match hair.map(|h| h.key.as_str()) {
                None => Hair::Bald,
                Some("hair_swoop") => Hair::Sweep,
                Some("hair_bun") => Hair::Bun,
                Some("hair_curls") => Hair::Curls,
                Some(_) => Hair::Crop,
            },
            color: hair
                .and_then(|h| {
                    HairColor::ALL
                        .iter()
                        .copied()
                        .find(|c| c.key() == h.variant)
                })
                .unwrap_or(HairColor::Black),
            eyes: body
                .eyes
                .as_ref()
                .and_then(|e| Eyes::ALL.iter().copied().find(|c| c.key() == e.variant))
                .unwrap_or(Eyes::Brown),
            wardrobe: body.wardrobe,
        }
    }
    pub fn apply(self, body: &mut CharacterBodySelections) {
        body.skin_color = self.skin.key().into();
        body.hair = match self.hair {
            Hair::Bald => None,
            style => Some(CompositeAnimationSelection {
                key: match style {
                    Hair::Crop => "hair_spiked",
                    Hair::Sweep => "hair_swoop",
                    Hair::Bun => "hair_bun",
                    Hair::Curls => "hair_curls",
                    Hair::Bald => unreachable!(),
                }
                .into(),
                variant: self.color.key().into(),
            }),
        };
        body.eyes = Some(CompositeAnimationSelection {
            key: "eyes".into(),
            variant: self.eyes.key().into(),
        });
        body.wardrobe = self.wardrobe;
    }
}
