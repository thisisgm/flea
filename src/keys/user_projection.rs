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
}

impl Sample {
    pub fn new(inputs: [Option<Input<'_>>; 2]) -> Option<Self> {
        Some(Self {
            first: OwnedInput::new(inputs[0]?),
            second: inputs[1].map(OwnedInput::new),
        })
    }

    fn matches(&self, binding: &UserBinding) -> bool {
        binding.matches(self.first.input())
            || self
                .second
                .as_ref()
                .is_some_and(|input| binding.matches(input.input()))
    }

    fn action(&self, preset: &str) -> Match {
        lookup_either(
            preset,
            Context::Listing,
            Frontend::Gui,
            self.first.input(),
            self.second.as_ref().map(OwnedInput::input),
        )
    }
}

/// Supported modifier masks each include both Caps states; absent masks stay unsupported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Projection {
    pub modifiers: Vec<u8>,
    pub samples: Vec<Sample>,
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
        // Each sample's holder so far: the action (and goto folder) of the earlier binding that answers it.
        let mut claimed: Vec<Option<Holder>> = vec![None; projection.samples.len()];
        self.bindings
            .iter()
            .map(|binding| {
                let (verdict, claims) =
                    verdict(binding, preset, plugin, projection, &actions, &claimed);
                if claims {
                    for (sample, claimed) in projection.samples.iter().zip(&mut claimed) {
                        if sample.matches(binding) {
                            claimed.get_or_insert(holder(binding));
                        }
                    }
                }
                verdict
            })
            .collect()
    }
}

// What a chord's holder does: two goto entries are the same only with the same folder.
type Holder<'a> = (&'a str, Option<&'a str>);

fn holder(binding: &UserBinding) -> Holder<'_> {
    (&binding.action, binding.goto())
}

// One binding's standing, and whether it now holds its chord against later lines.
fn verdict(
    binding: &UserBinding,
    preset: &str,
    plugin: &dyn Fn(&str) -> bool,
    projection: &Projection,
    actions: &[Match],
    claimed: &[Option<Holder>],
) -> (Verdict, bool) {
    let replaced = binding.replaced();
    if !binding.applies(preset) || binding.is_plugin() && !plugin(&binding.action) {
        return (Verdict::Inactive, false);
    }
    if !binding.is_plugin()
        && builtin(&binding.action).is_none()
        && !binding.removes()
        && binding.goto().is_none()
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
    let mut hit = false;
    let mut repeated = false;
    for ((sample, action), claimed) in projection.samples.iter().zip(actions).zip(claimed) {
        if !sample.matches(binding) {
            continue;
        }
        reachable = true;
        // With `replaces`, an earlier holder of the same action is that key in another preset, not a repeat (v0.4.3 otherwise).
        repeated |= claimed.is_some_and(|by| replaced.is_none() || by != holder(binding));
        match action {
            Match::Action(action) if Some(*action) == replaced => hit = true,
            Match::Action(action) => {
                taken.get_or_insert(*action);
            }
            Match::Suppressed => {
                taken.get_or_insert("");
            }
            Match::Unbound => {}
        }
    }
    match (taken, replaced) {
        // An earlier entry gives this chord to another action, so this one is the repeat even where it replaces.
        (_, Some(_)) if repeated => (Verdict::Repeated, false),
        (Some(action), _) => (Verdict::Taken(action), false),
        _ if repeated => (Verdict::Repeated, false),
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

// A built-in the key table has, a goto entry, or a plugin action an enabled plugin declares.
fn runs(binding: &UserBinding, plugin: &dyn Fn(&str) -> bool) -> bool {
    if binding.is_plugin() {
        plugin(&binding.action)
    } else {
        builtin(&binding.action).is_some() || binding.goto().is_some()
    }
}
