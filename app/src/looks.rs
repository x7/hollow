use std::collections::BTreeMap;
use std::path::Path;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::recent::{read_json, write_json};
use crate::theme::rgb;

const FILE: &str = "looks.json";

pub const ICONS: [(&str, &str); 40] = [
    ("wallet", "Wallet"),
    ("banknote", "Cash"),
    ("credit-card", "Card"),
    ("piggy-bank", "Piggy bank"),
    ("receipt", "Receipts"),
    ("shopping-bag", "Shopping"),
    ("vault", "Vault"),
    ("snowflake", "Cold storage"),
    ("archive", "Archive"),
    ("box", "Box"),
    ("landmark", "Bank"),
    ("umbrella", "Rainy day"),
    ("briefcase", "Work"),
    ("building", "Business"),
    ("store", "Shop"),
    ("laptop", "Laptop"),
    ("smartphone", "Phone"),
    ("server", "Server"),
    ("wrench", "Tools"),
    ("palette", "Art"),
    ("house", "Home"),
    ("heart", "Donations"),
    ("gift", "Gifts"),
    ("users", "Shared"),
    ("baby", "Children"),
    ("graduation-cap", "Studies"),
    ("book-open", "Books"),
    ("paw-print", "Pets"),
    ("music", "Music"),
    ("camera", "Photography"),
    ("gamepad-2", "Games"),
    ("coffee", "Coffee"),
    ("utensils", "Food"),
    ("globe", "Travel"),
    ("plane", "Flights"),
    ("car", "Car"),
    ("bike", "Bike"),
    ("mountain", "Outdoors"),
    ("sprout", "Garden"),
    ("star", "Favourite"),
];

pub const ACCENTS: [(&str, u32, u32); 6] = [
    ("Sand", 0xd6b58c, 0x8a6a3f),
    ("Clay", 0xc4826a, 0x9c5239),
    ("Ochre", 0xc9a052, 0x86651c),
    ("Moss", 0x9aab87, 0x586b43),
    ("Steel", 0x8fa4bd, 0x47607c),
    ("Plum", 0xb094b3, 0x76547a),
];

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub icon: String,
    pub accent: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Look { icon: ICONS[0].0.into(), accent: None }
    }
}

impl Look {
    pub fn tint(&self, dark: bool) -> Option<Color32> {
        let name = self.accent.as_deref()?;
        let (_, on_dark, on_light) = ACCENTS.iter().find(|(key, _, _)| *key == name)?;

        Some(rgb(crate::theme::pick(dark, *on_dark, *on_light)))
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Looks(BTreeMap<String, Look>);

impl Looks {
    pub fn load(home: &Path) -> Looks {
        read_json(home, FILE)
    }

    pub fn get(&self, path: &Path) -> Look {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();

        self.0.get(name).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, home: &Path, path: &Path, look: Look) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return };
        self.0.insert(name.to_owned(), look);
        write_json(home, FILE, self);
    }

    pub fn forget(&mut self, home: &Path, path: &Path) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return };
        if self.0.remove(name).is_some() {
            write_json(home, FILE, self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_look_survives_reload_and_removal() {
        let home = std::env::temp_dir().join(format!("hollow-looks-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join("savings.hollow");
        let look = Look { icon: "vault".into(), accent: Some("Ochre".into()) };
        assert_eq!(Looks::load(&home).get(&path), Look::default());

        let mut looks = Looks::load(&home);
        looks.set(&home, &path, look.clone());
        assert_eq!(Looks::load(&home).get(&path), look);

        looks.forget(&home, &path);
        assert_eq!(Looks::load(&home).get(&path), Look::default());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn unknown_accent_is_ignored() {
        let look = Look { icon: "box".into(), accent: Some("Neon".into()) };
        assert_eq!(look.tint(true), None);
    }
}
