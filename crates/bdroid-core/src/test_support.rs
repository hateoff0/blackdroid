// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test fixtures.

use std::fs;
use std::path::Path;

use crate::instance::{INSTANCE_FILE, InstanceName, default_config};
use crate::paths::instance_dir;

pub(crate) fn write_instance(home: &Path, id: &str, text: &str) {
    let dir = instance_dir(home, id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(INSTANCE_FILE), text).unwrap();
}

pub(crate) fn valid_toml(id: &str) -> String {
    toml::to_string(&default_config(&InstanceName::new(id).unwrap())).unwrap()
}
