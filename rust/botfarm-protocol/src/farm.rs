use crate::{EntityData, EntityId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Produce {
    Tomatoes,
    Basil,
    Preserves,
}

impl Produce {
    pub const ALL: [Self; 3] = [Self::Tomatoes, Self::Basil, Self::Preserves];
    pub fn label(self) -> &'static str {
        match self {
            Self::Tomatoes => "Tomatoes",
            Self::Basil => "Basil",
            Self::Preserves => "Preserves",
        }
    }

    pub fn price(self) -> u32 {
        match self {
            Self::Preserves => 5,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Specialty {
    MarketGarden,
    HerbKitchen,
}

impl Specialty {
    pub fn label(self) -> &'static str {
        match self {
            Self::MarketGarden => "Market garden",
            Self::HerbKitchen => "Herb kitchen",
        }
    }

    pub fn crop(self) -> Produce {
        match self {
            Self::MarketGarden => Produce::Tomatoes,
            Self::HerbKitchen => Produce::Basil,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub product: Produce,
    pub units: u32,
    pub started: f64,
    pub ready: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Farmstead {
    pub owner: UserId,
    pub name: String,
    pub specialty: Specialty,
    pub stock: BTreeMap<Produce, u32>,
    pub coins: u32,
    pub workshop_upgraded: bool,
    pub wagon_upgraded: bool,
    pub batch: Option<Batch>,
    #[serde(default)]
    pub skills: crate::market::MarketSkills,
    #[serde(default)]
    pub request: crate::market::TomatoRequest,
}

pub const UPGRADE_COST: u32 = 8;
pub const RECIPE: [(Produce, u32); 2] = [(Produce::Tomatoes, 3), (Produce::Basil, 1)];

impl Farmstead {
    pub fn count(&self, product: Produce) -> u32 {
        self.stock.get(&product).copied().unwrap_or(0)
    }
    pub fn capacity(&self) -> u32 {
        (if self.wagon_upgraded { 8 } else { 4 }) + 2 * self.skills.hauling
    }
    pub fn yield_for(&self, product: Produce) -> u32 {
        let base = match product {
            Produce::Tomatoes => 6,
            Produce::Basil => 4,
            Produce::Preserves => 3,
        };
        let harvest = if self.workshop_upgraded {
            base * 2
        } else {
            base
        };
        harvest
            + if product == self.specialty_product() {
                self.skills.production * 2
            } else {
                0
            }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Freight {
    pub source: EntityId,
    pub destination: EntityId,
    pub product: Produce,
    pub units: u32,
    pub departed: f64,
    pub arrival: f64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action")]
pub enum FarmAction {
    Found {
        name: String,
        specialty: Specialty,
    },
    Grow,
    Cook,
    DepositTomatoes,
    Sell {
        product: Produce,
        units: u32,
    },
    RequestTomatoes {
        number: u32,
    },
    CancelRequest {
        number: u32,
    },
    SupplyKitchen {
        destination: EntityId,
        number: u32,
        units: u32,
    },
    MarketDelivery {
        day: u32,
        product: Produce,
        units: u32,
    },
    OpenMarket {
        day: u32,
        commission: crate::market::Commission,
    },
    LearnSkill {
        skill: crate::market::Skill,
        rank: u32,
    },
    UpgradeWorkshop,
    UpgradeWagon,
    Dispatch {
        destination: EntityId,
        product: Produce,
        units: u32,
    },
}

impl EntityData {
    pub fn farm(&self) -> Option<&Farmstead> {
        self.components.iter().find_map(|c| match c {
            crate::Component::Farmstead(farm) => Some(farm),
            _ => None,
        })
    }
    pub fn freight(&self) -> Option<&Freight> {
        self.components.iter().find_map(|c| match c {
            crate::Component::Freight(load) => Some(load),
            _ => None,
        })
    }
}
