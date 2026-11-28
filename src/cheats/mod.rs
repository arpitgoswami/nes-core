//! Cheat codes: Game Genie ROM patches and frozen RAM values.
//!
//! Two formats are accepted:
//!
//! * **Game Genie**, six or eight letters from `APZLGITYEOXUKSVN`. These patch
//!   what the CPU reads from `$8000-$FFFF`; eight-letter codes only apply while
//!   the original byte matches the compare value, which keeps bank-switched
//!   games safe.
//! * **RAM**, written `AAAA:VV` in hex (for example `0075:09`). The value is
//!   written into CPU RAM (`$0000-$07FF`) every frame, which freezes things
//!   such as a lives counter.

use serde::{Deserialize, Serialize};

/// A decoded cheat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatKind {
    GameGenie {
        addr: u16,
        value: u8,
        compare: Option<u8>,
    },
    Ram {
        addr: u16,
        value: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatError {
    Empty,
    BadLength(usize),
    BadLetter(char),
    BadRam,
}

impl std::fmt::Display for CheatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheatError::Empty => write!(f, "Enter a code first"),
            CheatError::BadLength(n) => write!(
                f,
                "Game Genie codes have 6 or 8 letters, this has {n}. RAM codes look like 0075:09"
            ),
            CheatError::BadLetter(c) => write!(f, "'{c}' is not a Game Genie letter"),
            CheatError::BadRam => write!(
                f,
                "RAM codes look like 0075:09 (address:value, hex, address below 0800)"
            ),
        }
    }
}

/// A named cheat as stored in the settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cheat {
    pub name: String,
    pub code: String,
    pub enabled: bool,
}

impl Cheat {
    pub fn kind(&self) -> Result<CheatKind, CheatError> {
        parse_code(&self.code)
    }
}

const GENIE_LETTERS: &str = "APZLGITYEOXUKSVN";

fn genie_digit(c: char) -> Result<u16, CheatError> {
    GENIE_LETTERS
        .find(c.to_ascii_uppercase())
        .map(|index| index as u16)
        .ok_or(CheatError::BadLetter(c))
}

/// Parses either a Game Genie code or a `AAAA:VV` RAM code.
pub fn parse_code(code: &str) -> Result<CheatKind, CheatError> {
    let code = code.trim();
    if code.is_empty() {
        return Err(CheatError::Empty);
    }
    if code.contains(':') || code.contains(' ') || code.chars().any(|c| c.is_ascii_digit()) {
        return parse_ram(code);
    }
    parse_genie(code)
}

fn parse_ram(code: &str) -> Result<CheatKind, CheatError> {
    let mut parts = code.split([':', ' ']).filter(|part| !part.is_empty());
    let (Some(addr), Some(value), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(CheatError::BadRam);
    };
    let addr = u16::from_str_radix(addr, 16).map_err(|_| CheatError::BadRam)?;
    let value = u8::from_str_radix(value, 16).map_err(|_| CheatError::BadRam)?;
    if addr >= 0x0800 {
        return Err(CheatError::BadRam);
    }
    Ok(CheatKind::Ram { addr, value })
}

fn parse_genie(code: &str) -> Result<CheatKind, CheatError> {
    let letters: Vec<char> = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if letters.len() != 6 && letters.len() != 8 {
        return Err(CheatError::BadLength(letters.len()));
    }
    let mut n = [0u16; 8];
    for (slot, letter) in n.iter_mut().zip(&letters) {
        *slot = genie_digit(*letter)?;
    }
    let addr = 0x8000
        + (((n[3] & 7) << 12)
            | ((n[5] & 7) << 8)
            | ((n[4] & 8) << 8)
            | ((n[2] & 7) << 4)
            | ((n[1] & 8) << 4)
            | (n[4] & 7)
            | (n[3] & 8));
    let eight = letters.len() == 8;
    let value_high = if eight { n[7] & 8 } else { n[5] & 8 };
    let value = ((n[1] & 7) << 4) | ((n[0] & 8) << 4) | (n[0] & 7) | value_high;
    let compare =
        eight.then(|| (((n[7] & 7) << 4) | ((n[6] & 8) << 4) | (n[6] & 7) | (n[5] & 8)) as u8);
    Ok(CheatKind::GameGenie {
        addr,
        value: value as u8,
        compare,
    })
}

/// Which comparison a memory-search step applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchFilter {
    Equal(u8),
    NotEqual(u8),
    Increased,
    Decreased,
    Changed,
    Unchanged,
}

/// Finds RAM addresses by watching how their values change, the usual way to
/// locate a lives counter or an invincibility timer.
#[derive(Debug, Clone, Default)]
pub struct MemorySearch {
    snapshot: Vec<u8>,
    candidates: Vec<u16>,
    active: bool,
}

impl MemorySearch {
    /// Starts over with every RAM address as a candidate.
    pub fn start(&mut self, ram: &[u8]) {
        self.snapshot = ram.to_vec();
        self.candidates = (0..ram.len() as u16).collect();
        self.active = true;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn candidates(&self) -> &[u16] {
        &self.candidates
    }

    /// Keeps only the candidates that satisfy `filter` against the current RAM.
    pub fn narrow(&mut self, ram: &[u8], filter: SearchFilter) {
        if !self.active {
            return;
        }
        let snapshot = &self.snapshot;
        self.candidates.retain(|&addr| {
            let now = ram[usize::from(addr)];
            let before = snapshot[usize::from(addr)];
            match filter {
                SearchFilter::Equal(value) => now == value,
                SearchFilter::NotEqual(value) => now != value,
                SearchFilter::Increased => now > before,
                SearchFilter::Decreased => now < before,
                SearchFilter::Changed => now != before,
                SearchFilter::Unchanged => now == before,
            }
        });
        self.snapshot = ram.to_vec();
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
