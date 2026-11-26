// SPDX-License-Identifier: GPL-3.0-or-later
//! Machine-readable CLI contract: commands, arguments and their constraints.

use bdroid_proto::ErrorKind;
use clap::{Arg, Command, CommandFactory};
use serde_json::{Map, Value, json};
use std::process::ExitCode;

/// The command tree without the human help wrappers. Stable enough for an agent to
/// discover nouns, flags and value enums without scraping `--help`.
fn describe_command(command: &Command) -> Value {
    let mut object = Map::new();
    object.insert("name".to_owned(), json!(command.get_name()));
    if let Some(version) = command.get_version() {
        object.insert("version".to_owned(), json!(version));
    }
    if let Some(about) = command.get_about() {
        object.insert("about".to_owned(), json!(about.to_string()));
    }
    let aliases: Vec<&str> = command.get_all_aliases().collect();
    if !aliases.is_empty() {
        object.insert("aliases".to_owned(), json!(aliases));
    }
    let args: Vec<Value> = command
        .get_arguments()
        .filter(|arg| !is_builtin(arg))
        .map(describe_arg)
        .collect();
    if !args.is_empty() {
        object.insert("args".to_owned(), Value::Array(args));
    }
    let subcommands: Vec<Value> = command
        .get_subcommands()
        .filter(|subcommand| !subcommand.is_hide_set())
        .map(describe_command)
        .collect();
    if !subcommands.is_empty() {
        object.insert("subcommands".to_owned(), Value::Array(subcommands));
    }
    Value::Object(object)
}

fn is_builtin(arg: &Arg) -> bool {
    let id = arg.get_id().as_str();
    arg.is_hide_set() || id == "help" || id == "version"
}

fn describe_arg(arg: &Arg) -> Value {
    let mut object = Map::new();
    let kind = if arg.is_positional() {
        "positional"
    } else if arg.get_action().takes_values() {
        "option"
    } else {
        "flag"
    };
    object.insert("name".to_owned(), json!(arg.get_id().as_str()));
    object.insert("kind".to_owned(), json!(kind));
    if let Some(long) = arg.get_long() {
        object.insert("long".to_owned(), json!(long));
    }
    if let Some(short) = arg.get_short() {
        object.insert("short".to_owned(), json!(short.to_string()));
    }
    object.insert("required".to_owned(), json!(arg.is_required_set()));
    if kind != "flag"
        && let Some(names) = arg.get_value_names()
    {
        let names: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
        object.insert("value_names".to_owned(), json!(names));
    }
    if kind == "option" {
        let possible: Vec<String> = arg
            .get_possible_values()
            .into_iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().to_owned())
            .collect();
        if !possible.is_empty() {
            object.insert("possible_values".to_owned(), json!(possible));
        }
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    if !defaults.is_empty() {
        object.insert("defaults".to_owned(), json!(defaults));
    }
    if let Some(help) = arg.get_help() {
        object.insert("help".to_owned(), json!(help.to_string()));
    }
    Value::Object(object)
}

/// Every stable `kind` a failure can carry, with the exit code the CLI maps it to.
/// Kept next to the command tree so an agent can plan its error handling up front.
fn error_kinds() -> Value {
    let kinds = [
        (
            ErrorKind::InvalidParams,
            "invalid command, argument or value",
        ),
        (ErrorKind::NotFound, "the named object does not exist"),
        (ErrorKind::Exists, "the object already exists"),
        (ErrorKind::State, "the instance is in the wrong state"),
        (ErrorKind::Precondition, "a precondition blocks the change"),
        (ErrorKind::AuthDenied, "the uid is not allowed"),
        (ErrorKind::Cancelled, "the caller cancelled or declined"),
        (
            ErrorKind::RootdUnavailable,
            "the privileged service is unreachable",
        ),
        (
            ErrorKind::DaemonUnavailable,
            "the user daemon is unreachable",
        ),
        (
            ErrorKind::ProtoMismatch,
            "the peer speaks another protocol version",
        ),
        (
            ErrorKind::StartFailed,
            "the guest or a process failed to start",
        ),
        (ErrorKind::Internal, "an unexpected local or daemon failure"),
    ];
    let entries: Map<String, Value> = kinds
        .into_iter()
        .map(|(kind, meaning)| {
            (
                kind.as_str().to_owned(),
                json!({ "exit_code": crate::exit_code(kind), "meaning": meaning }),
            )
        })
        .collect();
    Value::Object(entries)
}

pub(crate) fn document() -> Value {
    let command = crate::Cli::command();
    json!({
        "name": command.get_name(),
        "version": env!("CARGO_PKG_VERSION"),
        "contract": {
            "output": "With `--json`, each command prints exactly one object or array on stdout; admin commands stream the privileged tool on stderr and report a non-zero privileged exit as the usual error object.",
            "errors": ["message", "hint", "kind", "exit_code"],
            "error_kinds": error_kinds(),
            "exit_codes": {
                "0": "ok",
                "1": "operational failure",
                "2": "usage",
                "3": "refused or precondition",
                "130": "interrupt",
            },
        },
        "data": bdroid_core::data_format_schemas(),
        "command": describe_command(&command),
    })
}

pub(crate) fn print() -> Result<ExitCode, Box<dyn std::error::Error>> {
    println!("{}", serde_json::to_string(&document())?);
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::document;

    fn subcommand<'a>(parent: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        parent["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|command| command["name"] == name)
            .unwrap_or_else(|| panic!("missing subcommand {name}"))
    }

    #[test]
    fn schema_lists_error_kinds_with_their_exit_codes() {
        let value = document();
        let kinds = &value["contract"]["error_kinds"];
        assert_eq!(kinds["E_INVALID_PARAMS"]["exit_code"], 2);
        assert_eq!(kinds["E_PRECONDITION"]["exit_code"], 3);
        assert_eq!(kinds["E_CANCELLED"]["exit_code"], 130);
        assert_eq!(kinds["E_DAEMON_UNAVAILABLE"]["exit_code"], 1);
        assert_eq!(kinds["E_INTERNAL"]["exit_code"], 1);
        assert_eq!(kinds.as_object().unwrap().len(), 12);
    }

    #[test]
    fn schema_publishes_the_on_disk_formats() {
        let value = document();
        for name in ["instance.toml", "config.toml", "runtime.toml", "image.toml"] {
            assert!(
                value["data"][name]["schema"]["properties"].is_object(),
                "{name} has no properties"
            );
        }
    }

    #[test]
    fn schema_names_the_cli_and_describes_nested_commands() {
        let value = document();
        assert_eq!(value["name"], "bdroid");
        assert_eq!(
            value["contract"]["exit_codes"]["3"],
            "refused or precondition"
        );

        let root = &value["command"];
        let reset = subcommand(root, "reset");
        let data = reset["args"]
            .as_array()
            .unwrap()
            .iter()
            .find(|arg| arg["name"] == "data")
            .unwrap();
        assert_eq!(data["required"], true);
        assert!(data.get("possible_values").is_none());

        let adb = subcommand(root, "adb");
        subcommand(adb, "push");
        subcommand(adb, "ui-dump");

        let container = subcommand(root, "container");
        subcommand(container, "start");

        let start = subcommand(root, "start");
        assert!(start.get("aliases").is_none());
        for old in ["up", "ensure"] {
            assert!(
                root["subcommands"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|command| command["name"] != old)
            );
        }

        let create = subcommand(root, "create");
        let mode = create["args"]
            .as_array()
            .unwrap()
            .iter()
            .find(|arg| arg["name"] == "mode")
            .unwrap();
        assert_eq!(
            mode["possible_values"],
            serde_json::json!(["shell", "direct", "headless"])
        );
        // Omitted means `user.default_mode`, resolved by the daemon.
        assert!(mode.get("defaults").is_none());
    }
}
