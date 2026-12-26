//! Resolve bindings against translated samples from the actual active keyboard group.
use super::{builtin, UserBinding, UserKeys, Verdict, MAX_BINDINGS, RESERVED};
use crate::keys::{lookup_either, Context, Frontend, Input, Match};

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnedInput {
    key: String,
    text: String,
    modifiers: u8,
}

impl OwnedInput {
    fn new(input: Input<'_>) -> Self {
        Self {
            key: input.key.into(),
            text: input.text.into(),
            modifiers: input.modifiers,
        }
    }

    fn without_text(&self) -> Input<'_> {
        Input {
            text: "",
            ..self.input()
        }
    }

    fn input(&self) -> Input<'_> {
        Input {
            key: &self.key,
            text: &self.text,
            modifiers: self.modifiers,
        }
    }
}

/// One raw stroke's two inputs, kept together in the same order as native lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    first: OwnedInput,
    second: Option<OwnedInput>,
    caps_lock: bool,
    /// What the key table is asked where the window reads the stroke another way, as a mirrored window reads Left and Right.
    read: Option<Box<(OwnedInput, Option<OwnedInput>)>>,
}

impl Sample {
    pub fn new(inputs: [Option<Input<'_>>; 2]) -> Option<Self> {
        Some(Self {
            first: OwnedInput::new(inputs[0]?),
            second: inputs[1].map(OwnedInput::new),
            caps_lock: false,
            read: None,
        })
    }

    pub fn with_caps_lock(mut self, on: bool) -> Self {
        self.caps_lock = on;
        self
    }

    // A physical ASCII letter can reach another text action only because Caps Lock flipped it.
    fn competing_caps_action(
        &self,
        binding: &UserBinding,
        preset: &str,
        action: Match,
        replaced: Option<&str>,
    ) -> Option<&'static str> {
        let Match::Action(id) = action else {
            return None;
        };
        let [letter] = self.first.text.as_bytes() else {
            return None;
        };
        if !self.caps_lock
            || replaced.is_none_or(|from| from == id)
            || binding.mods == "text"
            || !letter.is_ascii_alphabetic()
            || !self.first.text.eq_ignore_ascii_case(&binding.key)
            || letter.is_ascii_uppercase() == (binding.mask & crate::keys::SHIFT != 0)
        {
            return None;
        }
        let (first, second) = self.table_inputs();
        let without_text = lookup_either(
            preset,
            Context::Listing,
            Frontend::Gui,
            first.without_text(),
            second.map(OwnedInput::without_text),
        );
        (without_text != action).then_some(id)
    }

    /// The same stroke as the window reads it. A binding still matches the keys pressed; the table answers for `read`,
    /// so a verdict names the action dispatch finds.
    pub fn read_as(mut self, read: [Option<Input<'_>>; 2]) -> Self {
        let read = read[0].map(|first| (OwnedInput::new(first), read[1].map(OwnedInput::new)));
        self.read = read
            .filter(|(first, second)| *first != self.first || *second != self.second)
            .map(Box::new);
        self
    }

    fn matches(&self, binding: &UserBinding) -> bool {
        binding.matches(self.first.input())
            || self
                .second
                .as_ref()
                .is_some_and(|input| binding.matches(input.input()))
    }

    fn table_inputs(&self) -> (&OwnedInput, Option<&OwnedInput>) {
        match self.read.as_deref() {
            Some((first, second)) => (first, second.as_ref()),
            None => (&self.first, self.second.as_ref()),
        }
    }

    fn action(&self, preset: &str) -> Match {
        let (first, second) = self.table_inputs();
        let found = lookup_either(
            preset,
            Context::Listing,
            Frontend::Gui,
            first.input(),
            second.map(OwnedInput::input),
        );
        if self.read.is_some() {
            crate::keys::mirrored_pane(found)
        } else {
            found
        }
    }
}

/// Supported modifier masks each include both Caps states; absent masks stay unsupported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Projection {
    pub modifiers: Vec<u8>,
    pub samples: Vec<Sample>,
}

impl Projection {
    /// The recorder uses a text entry when a new physical binding shares its key with another Caps Lock action.
    pub fn has_caps_conflict(&self, preset: &str, binding: &UserBinding) -> bool {
        let replaced = binding.replaced();
        replaced.is_some()
            && binding.mods != "text"
            && self.samples.iter().any(|sample| {
                sample.caps_lock
                    && sample.matches(binding)
                    && sample
                        .competing_caps_action(binding, preset, sample.action(preset), replaced)
                        .is_some()
            })
    }
}

impl UserKeys {
    /// Analyze potential conflicts, without claiming a raw sample survives native composition.
    pub fn verdicts(
        &self,
        preset: &str,
        plugin: &dyn Fn(&str) -> bool,
        projection: &Projection,
    ) -> Vec<Verdict> {
        let preset = crate::keys::preset(preset);
        let actions: Vec<_> = projection
            .samples
            .iter()
            .map(|sample| sample.action(preset))
            .collect();
        // Each sample's holder so far: the action of the earlier binding that answers it.
        let mut claimed: Vec<Option<&str>> = vec![None; projection.samples.len()];
        self.bindings
            .iter()
            .map(|binding| {
                let (verdict, claims) =
                    verdict(binding, preset, plugin, projection, &actions, &claimed);
                if claims {
                    let replaced = binding.replaced();
                    for ((sample, action), claimed) in
                        projection.samples.iter().zip(&actions).zip(&mut claimed)
                    {
                        if sample.matches(binding)
                            && sample
                                .competing_caps_action(binding, preset, *action, replaced)
                                .is_none()
                        {
                            claimed.get_or_insert(&binding.action);
                        }
                    }
                }
                verdict
            })
            .collect()
    }
}

/// New default chords that yield to existing user entries from an older release.
pub fn upgrade_default(action: &str) -> bool {
    matches!(
        action,
        "jumpTo"
            | "nextJumpMatch"
            | "prevJumpMatch"
            | "commandPalette"
            | "focusLeftPane"
            | "focusRightPane"
    )
}

// One binding's standing, and whether it now holds its chord against later lines.
fn verdict(
    binding: &UserBinding,
    preset: &str,
    plugin: &dyn Fn(&str) -> bool,
    projection: &Projection,
    actions: &[Match],
    claimed: &[Option<&str>],
) -> (Verdict, bool) {
    let mut replaced = binding.replaced();
    if !binding.applies(preset) || binding.is_plugin() && !plugin(&binding.action) {
        return (Verdict::Inactive, false);
    }
    if !binding.is_plugin()
        && builtin(&binding.action).is_none()
        && !binding.removes()
        && binding.path.is_none()
    {
        return (Verdict::Unknown, false);
    }
    if binding.mods != "text"
        && RESERVED
            .iter()
            .any(|(mask, key)| *mask == binding.mask && binding.key.eq_ignore_ascii_case(key))
    {
        return (Verdict::Taken(""), false);
    }
    if binding
        .required_modifiers()
        .iter()
        .any(|mask| !projection.modifiers.contains(mask))
    {
        return (Verdict::Unavailable, false);
    }
    let mut reachable = false;
    // The first action other than the replaced one that answers the chord; without `replaces` that is any action.
    let mut taken = None;
    let mut upgrade = None;
    let mut caps_taken = None;
    let mut hit = false;
    let mut repeated = false;
    for ((sample, action), claimed) in projection.samples.iter().zip(actions).zip(claimed) {
        if !sample.matches(binding) {
            continue;
        }
        reachable = true;
        if let Some(id) = sample.competing_caps_action(binding, preset, *action, replaced) {
            caps_taken.get_or_insert(id);
            continue;
        }
        // With `replaces`, an earlier holder of the same action is that key in another preset, not a repeat (v0.4.3 otherwise).
        repeated |= claimed
            .is_some_and(|by| replaced.is_none() || binding.path.is_some() || by != binding.action);
        match action {
            Match::Action(action) if Some(*action) == replaced => hit = true,
            // Commander's other-pane chords took these from open and close in place, which an older entry still names.
            Match::Action(action @ "openInOtherPane")
                if let Some(from @ ("openInPlace" | "closeInPlace")) = replaced
                    && sample.action("default") == Match::Action(from) =>
            {
                replaced = Some(*action);
                hit = true;
            }
            Match::Action(action) if replaced.is_none() && upgrade_default(action) => {
                upgrade.get_or_insert(*action);
            }
            Match::Action(action) => {
                taken.get_or_insert(*action);
            }
            Match::Suppressed => {
                taken.get_or_insert("");
            }
            Match::Unbound => {}
        }
    }
    // A replacement that reaches its named action leaves the opposite-case action alone at dispatch.
    match (if hit { taken } else { taken.or(caps_taken) }, replaced) {
        // An earlier entry gives this chord to another action, so this one is the repeat even where it replaces.
        (_, Some(_)) if repeated => (Verdict::Repeated, false),
        (Some(action), _) => (Verdict::Taken(action), false),
        _ if repeated => (Verdict::Repeated, false),
        (None, None) if let Some(from) = upgrade => (Verdict::Replaces(from), true),
        (None, Some(from)) if binding.removes() && reachable => (Verdict::Removed(from), hit),
        (None, Some(from)) if hit => (Verdict::Replaces(from), true),
        _ if reachable => (Verdict::Live, true),
        _ => (Verdict::Unavailable, false),
    }
}

impl UserKeys {
    /// Dispatch uses the same resolved standing as Settings, without allocating or resampling.
    pub fn find(
        &self,
        preset: &str,
        input: Input<'_>,
        plugin: &dyn Fn(&str) -> bool,
        verdicts: &[Verdict],
    ) -> Option<&UserBinding> {
        self.pressed(preset, input, verdicts)?
            .find(|(binding, verdict)| verdict.answers() && runs(binding, plugin))
            .map(|(binding, _)| binding)
    }

    /// The binding taking a chord from `dispatched` (`replaces`), or `Some(None)` for a Remove entry; None keeps the table's.
    pub fn find_override(
        &self,
        preset: &str,
        input: Input<'_>,
        dispatched: &str,
        plugin: &dyn Fn(&str) -> bool,
        verdicts: &[Verdict],
    ) -> Option<Option<&UserBinding>> {
        let (binding, _) = self.pressed(preset, input, verdicts)?.find(|(_, verdict)| {
            matches!(verdict, Verdict::Replaces(from) | Verdict::Removed(from) if *from == dispatched)
        })?;
        if binding.removes() {
            return Some(None);
        }
        runs(binding, plugin).then_some(Some(binding))
    }

    // The bindings for this preset that match the input, beside their verdicts; None while the verdicts are stale.
    fn pressed<'a, 'v, 'i>(
        &'a self,
        preset: &str,
        input: Input<'i>,
        verdicts: &'v [Verdict],
    ) -> Option<impl Iterator<Item = (&'a UserBinding, &'v Verdict)> + use<'a, 'v, 'i>> {
        let preset = crate::keys::preset(preset);
        (verdicts.len() == self.bindings.len()).then(|| {
            self.bindings
                .iter()
                .zip(verdicts)
                .take(MAX_BINDINGS)
                .filter(move |(binding, _)| binding.applies(preset) && binding.matches(input))
        })
    }
}

// A folder jump, a built-in the key table has, or an action an enabled plugin declares.
fn runs(binding: &UserBinding, plugin: &dyn Fn(&str) -> bool) -> bool {
    if binding.is_plugin() {
        plugin(&binding.action)
    } else {
        binding.path.is_some() || builtin(&binding.action).is_some()
    }
}
