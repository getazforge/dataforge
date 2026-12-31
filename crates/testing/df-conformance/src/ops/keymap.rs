//! `keymap_compare`: what differs between the keymaps bundled for each desktop.

use anyhow::anyhow;
use df_core::keymap::{Action, Chord, Desktop, Key, Keymap};

use super::{Check, OpError, OpOutcome, OpResult, Params, report_checks};
use crate::case::Case;

pub fn run(case: &Case, params: &Params<'_>) -> OpResult {
    params.only(&["schemes", "actions"])?;
    let desktops = named(params, "schemes", Desktop::from_id)?;
    let actions = named(params, "actions", Action::from_id)?;
    let schemes: Vec<(Desktop, Keymap)> = desktops
        .into_iter()
        .map(|desktop| (desktop, Keymap::for_desktop(desktop)))
        .collect();
    let (differing, identical): (Vec<Action>, Vec<Action>) =
        actions.into_iter().partition(|&action| {
            schemes
                .iter()
                .any(|(_, scheme)| scheme.shortcut(action) != schemes[0].1.shortcut(action))
        });

    let bindings: Vec<String> = [&identical[..], &differing[..]]
        .concat()
        .into_iter()
        .map(|action| describe(&schemes, action))
        .collect();
    let identical = format!("{} are identical in all schemes", listed(&identical));
    let alternatives = alternatives_line(&schemes, &differing);
    let reachable = reachability_line(&schemes);

    let report = report_checks(case, |line| {
        let actual = if line.ends_with("are identical in all schemes") {
            &identical
        } else if line.contains("per-desktop alternative") {
            &alternatives
        } else if line.contains("stays reachable") {
            &reachable
        } else {
            return None;
        };
        let mut check = Check::equals(line, actual);
        check.detail = format!("{}; {}", check.detail, bindings.join("; "));
        Some(check)
    });
    Ok(OpOutcome {
        report,
        ..OpOutcome::default()
    })
}

/// A list parameter whose every entry is a name DataForge knows.
fn named<T>(
    params: &Params<'_>,
    key: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, OpError> {
    let names = params.strings(key)?;
    if names.is_empty() {
        return Err(OpError::Failed(anyhow!("parameter `{key}` is missing")));
    }
    names
        .into_iter()
        .map(|name| {
            parse(name)
                .ok_or_else(|| OpError::Pending(format!("`{key}: {name}` is not implemented yet")))
        })
        .collect()
}

/// States that each differing action leaves the default only where the desktop
/// reserves it, naming those chords; or says which binding breaks that.
fn alternatives_line(schemes: &[(Desktop, Keymap)], differing: &[Action]) -> String {
    let base = Keymap::base();
    // The reserved chords that forced a move, with the desktops that reserve them.
    let mut collisions: Vec<(String, Vec<Desktop>)> = Vec::new();
    for &action in differing {
        for (desktop, scheme) in schemes {
            let (Some(default), Some(bound)) = (base.shortcut(action), scheme.shortcut(action))
            else {
                return format!("{} is unbound in {}", action.id(), desktop.id());
            };
            let reserved = desktop.reserved();
            let collides = reserved.contains(&default.first);
            if collides == (bound == default) || reserved.contains(&bound.first) {
                return format!("{} is on {bound} in {}", action.id(), desktop.id());
            }
            if !collides {
                continue;
            }
            let kind = kind_of(default.first);
            match collisions.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, desktops)) if desktops.contains(desktop) => {}
                Some((_, desktops)) => desktops.push(*desktop),
                None => collisions.push((kind, vec![*desktop])),
            }
        }
    }
    let collisions: Vec<String> = collisions
        .into_iter()
        .map(|(kind, desktops)| {
            let names: Vec<&str> = desktops.into_iter().map(Desktop::label).collect();
            format!("{kind} on {}", names.join("/"))
        })
        .collect();
    format!(
        "{} have a per-desktop alternative where the default collides ({})",
        listed(differing),
        collisions.join(", ")
    )
}

fn reachability_line(schemes: &[(Desktop, Keymap)]) -> String {
    let problems: Vec<String> = schemes
        .iter()
        .flat_map(|(desktop, scheme)| {
            scheme
                .problems(desktop.reserved())
                .into_iter()
                .map(|problem| format!("{}: {problem}", desktop.id()))
        })
        .collect();
    if problems.is_empty() {
        "every action stays reachable in every scheme".to_owned()
    } else {
        problems.join(", ")
    }
}

/// How a report names a colliding chord: all function keys go together.
fn kind_of(chord: Chord) -> String {
    match chord.key {
        Key::Function(_) => "function keys".to_owned(),
        _ => chord.to_string(),
    }
}

/// `a`, `a and b`, or `a, b and c`.
fn listed(actions: &[Action]) -> String {
    let ids: Vec<&str> = actions.iter().map(|action| action.id()).collect();
    match ids.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => ids.concat(),
    }
}

/// `find_usages: Alt+Shift+F7 on gnome, ...`
fn describe(schemes: &[(Desktop, Keymap)], action: Action) -> String {
    let chords: Vec<String> = schemes
        .iter()
        .map(|(desktop, scheme)| {
            let chord = scheme
                .shortcut(action)
                .map_or_else(|| "nothing".to_owned(), |chord| chord.to_string());
            format!("{chord} on {}", desktop.id())
        })
        .collect();
    format!("{}: {}", action.id(), chords.join(", "))
}
