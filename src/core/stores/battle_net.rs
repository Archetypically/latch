//! Battle.net: its agent's `product.db` lists what it installed and where.
//!
//! That file names no exe, and Battle.net keeps each game's own settings
//! online, so Latch carries a short list of its games' exes. A game missing
//! from the list, or whose exe has a new name, gets a guess from its folder.

use std::path::PathBuf;

use super::exe::find_named;
use super::{FoundGame, Store, inside, skip};

/// A Battle.net product Latch knows.
struct Known {
    /// Its code in `product.db`.
    code: &'static str,
    name: &'static str,
    exe: &'static str,
    /// The folder it runs from, where several products share one install.
    folder: &'static str,
}

const fn known(
    code: &'static str,
    name: &'static str,
    exe: &'static str,
    folder: &'static str,
) -> Known {
    Known {
        code,
        name,
        exe,
        folder,
    }
}

const KNOWN: [Known; 15] = [
    known("pro", "Overwatch", "Overwatch.exe", ""),
    known("wow", "World of Warcraft", "Wow.exe", "_retail_"),
    known("wowf", "World of Warcraft: Forever", "Wow.exe", "_forever_"),
    known(
        "wow_classic",
        "World of Warcraft Classic",
        "WowClassic.exe",
        "_classic_",
    ),
    known(
        "wow_classic_era",
        "World of Warcraft Classic Era",
        "WowClassic.exe",
        "_classic_era_",
    ),
    known("fenris", "Diablo IV", "Diablo IV.exe", ""),
    known("d3", "Diablo III", "Diablo III64.exe", ""),
    known("osi", "Diablo II: Resurrected", "D2R.exe", ""),
    known("anbs", "Diablo Immortal", "DiabloImmortal.exe", ""),
    known("hsb", "Hearthstone", "Hearthstone.exe", ""),
    known(
        "hero",
        "Heroes of the Storm",
        "HeroesOfTheStorm_x64.exe",
        "",
    ),
    known("s1", "StarCraft", "StarCraft.exe", ""),
    known("s2", "StarCraft II", "SC2_x64.exe", ""),
    known("w3", "Warcraft III: Reforged", "Warcraft III.exe", ""),
    known("aris", "DOOM: The Dark Ages", "DOOMTheDarkAges.exe", ""),
];

/// The games in a `product.db`.
pub fn games(product_db: &[u8]) -> Vec<FoundGame> {
    products(product_db)
        .into_iter()
        .filter_map(|product| {
            let known = KNOWN
                .iter()
                .find(|k| k.code.eq_ignore_ascii_case(&product.code));
            let folder = product.folder;
            let Some(known) = known else {
                // Battle.net names the folder after the game.
                let name = folder.file_name()?.to_string_lossy().into_owned();
                return FoundGame::new(Store::BattleNet, &name, &folder, &[]);
            };
            let folder = inside(&folder, known.folder)
                .filter(|own| own.is_dir())
                .unwrap_or(folder);
            match find_named(&folder, known.exe) {
                Some(exe) => Some(FoundGame {
                    name: known.name.to_owned(),
                    store: Store::BattleNet,
                    folder,
                    exes: vec![exe],
                    sure: true,
                }),
                None => FoundGame::new(Store::BattleNet, known.name, &folder, &[]),
            }
        })
        .collect()
}

struct Product {
    code: String,
    folder: PathBuf,
}

/// The installed products, without Battle.net itself. Protobuf, of which
/// Latch reads: product 1 { code 2, settings 3 { folder 1 }, state 4 { base 1
/// { installed 1, playable 2 } } }.
fn products(bytes: &[u8]) -> Vec<Product> {
    Message(bytes)
        .messages(1)
        .filter_map(|product| {
            let code = product.text(2)?;
            let folder = product.messages(3).next()?.text(1)?;
            let ready = product
                .messages(4)
                .next()
                .and_then(|state| state.messages(1).next())
                .is_none_or(|base| base.flag(1) || base.flag(2));
            let own = ["agent", "bna", "battle.net"].contains(&code.to_ascii_lowercase().as_str());
            let folder = PathBuf::from(folder);
            if own {
                return None;
            }
            let why = if !ready {
                "Battle.net still installs it"
            } else if !folder.is_absolute() {
                "its record has no full folder path"
            } else {
                return Some(Product { code, folder });
            };
            skip(Store::BattleNet, &code, why);
            None
        })
        .collect()
}

/// A protobuf message.
#[derive(Clone, Copy)]
struct Message<'a>(&'a [u8]);

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Other,
}

impl<'a> Message<'a> {
    /// Its fields by number, up to the first thing that is no protobuf.
    fn fields(self) -> impl Iterator<Item = (u64, Field<'a>)> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            let head = varint(&mut rest)?;
            let field = match head & 7 {
                0 => Field::Number(varint(&mut rest)?),
                1 => take(&mut rest, 8).map(|_| Field::Other)?,
                2 => {
                    let size = usize::try_from(varint(&mut rest)?).ok()?;
                    Field::Bytes(take(&mut rest, size)?)
                }
                5 => take(&mut rest, 4).map(|_| Field::Other)?,
                _ => return None,
            };
            Some((head >> 3, field))
        })
    }

    fn messages(self, tag: u64) -> impl Iterator<Item = Self> {
        self.fields().filter_map(move |(at, field)| match field {
            Field::Bytes(bytes) if at == tag => Some(Message(bytes)),
            _ => None,
        })
    }

    fn text(self, tag: u64) -> Option<String> {
        self.messages(tag)
            .next()
            .and_then(|field| String::from_utf8(field.0.to_owned()).ok())
            .filter(|text| !text.is_empty())
    }

    fn flag(self, tag: u64) -> bool {
        self.fields()
            .any(|(at, field)| at == tag && matches!(field, Field::Number(n) if n != 0))
    }
}

fn varint(rest: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(rest, 1)?[0];
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn take<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(count)?;
    *rest = after;
    Some(taken)
}
