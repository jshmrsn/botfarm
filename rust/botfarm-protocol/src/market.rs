//! The shared order book and farm skills. Reservations live on traveling wagons.
use crate::{
    EntityData, EntityId,
    farm::{Farmstead, Freight, Produce, Specialty},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MARKET_ID: &str = "village-market";
pub const MAX_SKILL: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Commission {
    #[default]
    VillagePicnic,
    SeedSwap,
    LanternSupper,
}

impl Commission {
    pub const ALL: [Self; 3] = [Self::VillagePicnic, Self::SeedSwap, Self::LanternSupper];

    pub fn title(self) -> &'static str {
        match self {
            Self::VillagePicnic => "The village picnic",
            Self::SeedSwap => "The seed swap",
            Self::LanternSupper => "The lantern supper",
        }
    }

    pub fn brief(self) -> &'static str {
        match self {
            Self::VillagePicnic => {
                "Pack fresh tomatoes and jars of preserves for lunch on the green."
            }
            Self::SeedSwap => {
                "Stock the growers’ exchange with ripe tomatoes and bunches of basil."
            }
            Self::LanternSupper => {
                "Fill the supper table with tomatoes, fresh herbs and preserves."
            }
        }
    }

    pub fn manifest(self) -> &'static [(Produce, u32)] {
        use Produce::*;
        match self {
            Self::VillagePicnic => &[(Tomatoes, 3), (Preserves, 3)],
            Self::SeedSwap => &[(Tomatoes, 6), (Basil, 4)],
            Self::LanternSupper => &[(Tomatoes, 6), (Basil, 2), (Preserves, 6)],
        }
    }
    pub fn bonus(self) -> u32 {
        match self {
            Self::VillagePicnic => 6,
            Self::SeedSwap => 4,
            Self::LanternSupper => 10,
        }
    }
}
pub fn supplier(p: Produce) -> Specialty {
    match p {
        Produce::Tomatoes => Specialty::MarketGarden,
        Produce::Basil | Produce::Preserves => Specialty::HerbKitchen,
    }
}
pub fn crate_price(p: Produce) -> u32 {
    p.price() + 1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VillageMarket {
    pub day: u32,
    pub commission: Commission,
    /// Delivered crates by farm. A completed manifest doubles as the payout receipt.
    pub deliveries: BTreeMap<EntityId, BTreeMap<Produce, u32>>,
}
impl VillageMarket {
    pub fn new(day: u32, commission: Commission) -> Self {
        Self {
            day,
            commission,
            deliveries: BTreeMap::new(),
        }
    }
    pub fn delivered(&self, p: Produce) -> u32 {
        self.deliveries
            .values()
            .filter_map(|stock| stock.get(&p))
            .sum()
    }
    pub fn needed(&self, p: Produce) -> u32 {
        self.commission
            .manifest()
            .iter()
            .find(|(kind, _)| *kind == p)
            .map_or(0, |(_, n)| n.saturating_sub(self.delivered(p)))
    }
    pub fn complete(&self) -> bool {
        self.commission
            .manifest()
            .iter()
            .all(|&(p, _)| self.needed(p) == 0)
    }
    pub fn in_transit<'a>(&self, p: Produce, wagons: impl Iterator<Item = &'a Freight>) -> u32 {
        wagons
            .filter(|w| w.destination == MARKET_ID && w.product == p)
            .map(|w| w.units)
            .sum()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Skill {
    Production,
    Hauling,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MarketSkills {
    pub ribbons: u32,
    pub fairs: u32,
    pub production: u32,
    pub hauling: u32,
}
impl MarketSkills {
    pub fn rank(&self, skill: Skill) -> u32 {
        match skill {
            Skill::Production => self.production,
            Skill::Hauling => self.hauling,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TomatoRequest {
    pub number: u32,
    pub remaining: u32,
}
impl TomatoRequest {
    pub fn open<'a>(&self, destination: &str, loads: impl Iterator<Item = &'a Freight>) -> u32 {
        let arriving: u32 = loads
            .filter(|w| w.destination == destination && w.product == Produce::Tomatoes)
            .map(|w| w.units)
            .sum();
        self.remaining.saturating_sub(arriving)
    }
}
impl Farmstead {
    pub fn specialty_product(&self) -> Produce {
        match self.specialty {
            Specialty::MarketGarden => Produce::Tomatoes,
            Specialty::HerbKitchen => Produce::Preserves,
        }
    }
}
impl EntityData {
    pub fn market(&self) -> Option<&VillageMarket> {
        self.components.iter().find_map(|c| match c {
            crate::Component::VillageMarket(m) => Some(m),
            _ => None,
        })
    }
}
