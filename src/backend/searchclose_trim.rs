#[cfg(test)]
use super::WalkProbes;
use super::{Arc, AtomicBool, Ordering};

#[derive(Default)]
pub(in crate::backend) struct CloseTrim {
    pub(in crate::backend) requested: Option<Arc<AtomicBool>>,
    #[cfg(test)]
    pub(in crate::backend) probes: Option<Arc<WalkProbes>>,
}

impl Drop for CloseTrim {
    fn drop(&mut self) {
        if !self
            .requested
            .as_ref()
            .is_some_and(|requested| requested.load(Ordering::Acquire))
        {
            return;
        }
        #[cfg(test)]
        if let Some(probes) = self.probes.clone() {
            flea::heap::with_give_back_probe(
                move || probes.observe_close_trim(),
                flea::heap::give_back,
            );
            return;
        }
        flea::heap::give_back();
    }
}
