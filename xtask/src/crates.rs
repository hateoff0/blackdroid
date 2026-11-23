// SPDX-License-Identifier: GPL-3.0-or-later
//! Crate map and budgets (plan 08 §4, ADR-0022: production LOC; raising requires an ADR).

pub struct Crate {
    pub name: &'static str,
    pub path: &'static str,
    pub loc_budget: u32,
    /// `None` = no numeric budget ("minimum"/"smithay + minimum" in plan 08 §4).
    pub dep_budget: Option<u32>,
}

pub const CRATES: &[Crate] = &[
    Crate {
        name: "bdroid-proto",
        path: "crates/bdroid-proto",
        loc_budget: 1400,
        dep_budget: None,
    },
    Crate {
        name: "bdroid-core",
        path: "crates/bdroid-core",
        loc_budget: 3000,
        dep_budget: Some(40),
    },
    Crate {
        name: "bdroid-client",
        path: "crates/bdroid-client",
        loc_budget: 800,
        dep_budget: Some(30),
    },
    Crate {
        name: "bdroidd",
        path: "crates/bdroidd",
        loc_budget: 6600,
        dep_budget: Some(120),
    },
    Crate {
        name: "bdroid-rootd",
        path: "crates/bdroid-rootd",
        loc_budget: 5000,
        dep_budget: Some(60),
    },
    Crate {
        name: "bdroid-cli",
        path: "crates/bdroid-cli",
        loc_budget: 5700,
        dep_budget: Some(100),
    },
    Crate {
        name: "bdroid-panel",
        path: "crates/bdroid-panel",
        loc_budget: 1000,
        dep_budget: None,
    },
    Crate {
        name: "bdroid-shell",
        path: "crates/bdroid-shell",
        loc_budget: 5500,
        dep_budget: None,
    },
    Crate {
        name: "bdroid-pointer",
        path: "crates/bdroid-pointer",
        loc_budget: 1200,
        dep_budget: Some(50),
    },
    Crate {
        name: "src-tauri",
        path: "apps/desktop/src-tauri",
        loc_budget: 600,
        dep_budget: None,
    },
    Crate {
        name: "xtask",
        path: "xtask",
        loc_budget: 1100,
        dep_budget: None,
    },
];
