//! Integration coverage for the production GUI and its helper processes.
#[path = "../../../src/i18n/test_catalogs.rs"]
mod test_catalogs;
use flea::i18n::{I18n, Paths};

#[path = "e2e_gui/child.rs"]
mod child;
#[path = "e2e_gui/g2_pv1_jail.rs"]
mod g2_pv1_jail;
#[path = "e2e_gui/g2_pv1_jail_closed.rs"]
mod g2_pv1_jail_closed;
#[path = "e2e_gui/g2_pv1_jail_early_exit.rs"]
mod g2_pv1_jail_early_exit;
#[path = "e2e_gui/g2_pv1_jail_owner.rs"]
mod g2_pv1_jail_owner;
#[path = "e2e_gui/g2_pv1_jail_pdf.rs"]
mod g2_pv1_jail_pdf;
#[path = "e2e_gui/gpui_scheduler_lock_order.rs"]
mod gpui_scheduler_lock_order;
#[path = "e2e_gui/office_inputs.rs"]
mod office_inputs;
#[path = "e2e_gui/pdf_inputs.rs"]
mod pdf_inputs;
#[path = "e2e_gui/pv3_helper.rs"]
mod pv3_helper;
#[path = "e2e_gui/pv3_helper_quality.rs"]
mod pv3_helper_quality;
#[path = "e2e_gui/startup_order.rs"]
mod startup_order;
#[path = "e2e_gui/svg.rs"]
mod svg;
#[path = "e2e_gui/svg_sandbox.rs"]
mod svg_sandbox;
#[path = "e2e_gui/svg_watchdog.rs"]
mod svg_watchdog;
#[path = "e2e_gui/theme_observers.rs"]
mod theme_observers;
#[path = "e2e_gui/uish_driver.rs"]
mod uish_driver;
