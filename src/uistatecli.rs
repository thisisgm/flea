use crate::jsondoc;
use crate::uistore;

// flea --ui-state, the window's path to the state file (the TUI writes it directly): no argument reads it, a JSON patch merges under the lock.
pub fn ui_state(args: &[String]) -> i32 {
    let store = match uistore::Store::user() {
        Ok(store) => store,
        Err(e) => {
            eprintln!("flea: {}", e);
            return 2;
        }
    };
    if args.len() > 3 {
        crate::usage("--ui-state takes nothing, or one JSON object");
    }
    let state = match args.get(2) {
        None => store.read(),
        Some(patch) => {
            let merged = jsondoc::parse(patch)
                .map_err(|e| format!("the ui.json patch is not JSON ({})", e))
                .and_then(|p| store.update_preferences(&p));
            match merged {
                Ok(next) => next,
                Err(e) => {
                    eprintln!("flea: {}", e);
                    return 2;
                }
            }
        }
    };
    print!("{}", jsondoc::render(&state));
    0
}
