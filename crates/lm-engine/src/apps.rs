//! "Always play this app on that strip."
//!
//! The session manager links app streams, so we do not link them ourselves: we
//! tell it where a stream belongs through `target.object` metadata. It only
//! restores a saved target when a stream is created, so a stream that fell back
//! to the default while the mixer restarted stays there unless we say again.

use std::collections::{BTreeMap, HashMap};

use lm_protocol::{AppRoute, StripId, StripKind, StripState};

use crate::registry::{GraphModel, NodeInfo};

pub type Rules = BTreeMap<String, StripId>;

/// A stream some app is playing sound through (not one of our own).
pub fn is_app_stream(node: &NodeInfo) -> bool {
    node.media_class == "Stream/Output/Audio" && !node.name.starts_with("lm.")
}

/// Every app that is playing or has a rule, sorted by name.
pub fn list(model: &GraphModel, rules: &Rules) -> Vec<AppRoute> {
    let mut playing: BTreeMap<&str, bool> = rules.keys().map(|name| (name.as_str(), false)).collect();
    for node in model.nodes.values().filter(|n| is_app_stream(n)) {
        playing.insert(&node.app, true);
    }
    playing
        .into_iter()
        .map(|(name, playing)| AppRoute { name: name.to_string(), strip: rules.get(name).copied(), playing })
        .collect()
}

/// Streams that must be (re)pointed: `(stream node id, target sink serial)`.
/// `sent` remembers what each stream was already told, so nothing is repeated.
pub fn pending_moves(
    model: &GraphModel,
    rules: &Rules,
    strips: &[StripState],
    sent: &HashMap<u32, u64>,
) -> Vec<(u32, u64)> {
    model
        .nodes
        .values()
        .filter(|n| is_app_stream(n))
        .filter_map(|stream| {
            let id = *rules.get(&stream.app)?;
            let strip = strips.iter().find(|s| s.id == id && s.kind == StripKind::Virtual)?;
            let sink = model.node_by_name(&strip.node_base())?;
            (sent.get(&stream.id) != Some(&sink.serial)).then_some((stream.id, sink.serial))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(nodes: &[(u32, u64, &str, &str, &str)]) -> GraphModel {
        let mut m = GraphModel::default();
        for &(id, serial, name, class, app) in nodes {
            m.nodes.insert(
                id,
                NodeInfo {
                    id,
                    serial,
                    name: name.into(),
                    description: name.into(),
                    media_class: class.into(),
                    app: app.into(),
                },
            );
        }
        m
    }

    fn stream(id: u32, app: &'static str) -> (u32, u64, &'static str, &'static str, &'static str) {
        (id, u64::from(id) + 1000, app, "Stream/Output/Audio", app)
    }

    fn strip(id: StripId, kind: StripKind) -> StripState {
        StripState {
            id,
            kind,
            label: "Test".into(),
            hw_key: None,
            online: true,
            gain_db: 0.0,
            mute: false,
            solo: false,
            routes: Default::default(),
            gate: Default::default(),
            comp: Default::default(),
            eq: Default::default(),
            denoise: None,
        }
    }

    fn rules(list: &[(&str, StripId)]) -> Rules {
        list.iter().map(|(a, s)| (a.to_string(), *s)).collect()
    }

    const BROWSER: (u32, u64, &str, &str, &str) = (30, 2033, "lm.strip.3", "Audio/Sink", "lm.strip.3");

    #[test]
    fn only_other_peoples_playback_streams_count_as_apps() {
        let m = model(&[
            stream(1, "Firefox"),
            (2, 2, "lm.strip.3.out", "Stream/Output/Audio", "lm.strip.3.out"),
            (3, 3, "recorder", "Stream/Input/Audio", "recorder"),
            BROWSER,
        ]);
        let apps: Vec<&NodeInfo> = m.nodes.values().filter(|n| is_app_stream(n)).collect();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].app, "Firefox");
    }

    #[test]
    fn lists_playing_and_remembered_apps_once_each() {
        let m = model(&[stream(1, "Firefox"), stream(2, "Firefox"), stream(3, "mpv")]);
        let got = list(&m, &rules(&[("Firefox", 3), ("vesktop", 4)]));
        let want = [("Firefox", Some(3), true), ("mpv", None, true), ("vesktop", Some(4), false)];
        let got: Vec<_> = got.iter().map(|a| (a.name.as_str(), a.strip, a.playing)).collect();
        assert_eq!(got, want);
    }

    /// Games launched once must not pile up: only apps the user chose a strip
    /// for stay listed after they close.
    #[test]
    fn closed_apps_stay_listed_only_if_a_strip_was_chosen() {
        let r = rules(&[("vesktop", 4)]);
        let running = model(&[stream(1, "vesktop"), stream(2, "some-game")]);
        assert_eq!(list(&running, &r).len(), 2);
        let left: Vec<String> = list(&GraphModel::default(), &r).into_iter().map(|a| a.name).collect();
        assert_eq!(left, ["vesktop"]);
    }

    #[test]
    fn every_stream_of_a_remembered_app_is_pointed_at_its_strip() {
        let m = model(&[stream(1, "Firefox"), stream(2, "Firefox"), stream(3, "mpv"), BROWSER]);
        let mut got = pending_moves(&m, &rules(&[("Firefox", 3)]), &[strip(3, StripKind::Virtual)], &HashMap::new());
        got.sort();
        assert_eq!(got, [(1, 2033), (2, 2033)]);
    }

    #[test]
    fn a_stream_is_told_again_only_when_the_strip_was_recreated() {
        let m = model(&[stream(1, "Firefox"), BROWSER]);
        let r = rules(&[("Firefox", 3)]);
        let strips = [strip(3, StripKind::Virtual)];
        assert!(pending_moves(&m, &r, &strips, &HashMap::from([(1, 2033)])).is_empty());
        // Same strip, older serial: the mixer restarted underneath the app.
        assert_eq!(pending_moves(&m, &r, &strips, &HashMap::from([(1, 1999)])), [(1, 2033)]);
    }

    #[test]
    fn nothing_moves_to_a_missing_or_hardware_strip() {
        let m = model(&[stream(1, "Firefox"), BROWSER]);
        let r = rules(&[("Firefox", 3)]);
        assert!(pending_moves(&m, &r, &[strip(3, StripKind::Hardware)], &HashMap::new()).is_empty());
        let gone = model(&[stream(1, "Firefox")]);
        assert!(pending_moves(&gone, &r, &[strip(3, StripKind::Virtual)], &HashMap::new()).is_empty());
    }
}
