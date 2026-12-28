use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

const KIB: i32 = 1 << 10;
const MIB: i32 = 1 << 20;

/// A row for a speed, with its unit.
#[derive(Clone)]
pub struct SpeedRow {
    pub row: adw::SpinRow,
    unit: gtk4::DropDown,
    /// While it's being shown, what's in it isn't the user's doing.
    loading: Rc<Cell<bool>>,
}

impl SpeedRow {
    /// `on_changed` gets it in bytes per second.
    pub fn new(title: &str, on_changed: impl Fn(i32) + 'static) -> Self {
        let row = super::rows::spin_row(title, 1.0, 1.0, 1.0);
        let unit = gtk4::DropDown::from_strings(&["KiB/s", "MiB/s"]);
        unit.set_valign(gtk4::Align::Center);
        unit.add_css_class("flat");
        row.add_suffix(&unit);
        let this = Self { row, unit, loading: Rc::default() };
        this.set_unit(KIB);
        let on_changed = Rc::new(on_changed);
        this.row.connect_value_notify({
            let (this, on_changed) = (this.downgrade(), on_changed.clone());
            move |_| {
                if let Some(this) = this().filter(|this| !this.loading.get()) {
                    on_changed(this.speed());
                }
            }
        });
        // The number stays, as it's written before its unit.
        this.unit.connect_selected_notify({
            let this = this.downgrade();
            move |_| {
                if let Some(this) = this().filter(|this| !this.loading.replace(true)) {
                    this.set_unit(this.unit());
                    this.loading.set(false);
                    on_changed(this.speed());
                }
            }
        });
        this
    }

    fn downgrade(&self) -> impl Fn() -> Option<Self> + 'static {
        let (row, unit, loading) = (self.row.downgrade(), self.unit.downgrade(), self.loading.clone());
        move || Some(Self { row: row.upgrade()?, unit: unit.upgrade()?, loading: loading.clone() })
    }

    fn unit(&self) -> i32 {
        if self.unit.selected() == 0 { KIB } else { MIB }
    }

    fn set_unit(&self, unit: i32) {
        let is_kib = unit == KIB;
        self.unit.set_selected(if is_kib { 0 } else { 1 });
        self.row.set_digits(if is_kib { 0 } else { 2 });
        let adjustment = self.row.adjustment();
        adjustment.set_lower(if is_kib { 1.0 } else { 0.01 });
        adjustment.set_upper(if is_kib { 999_999.0 } else { 2000.0 });
        adjustment.set_step_increment(if is_kib { 10.0 } else { 1.0 });
    }

    fn speed(&self) -> i32 {
        (self.row.value() * f64::from(self.unit())).round() as i32
    }

    pub fn show(&self, speed: i32) {
        // Its unit doesn't change while it's being written.
        if self.speed() == speed {
            return;
        }
        self.loading.set(true);
        let unit = unit_for(speed);
        self.set_unit(unit);
        self.row.set_value(f64::from(speed) / f64::from(unit));
        self.loading.set(false);
    }
}

/// The largest one that tells `speed` with two decimals.
fn unit_for(speed: i32) -> i32 {
    let hundredths = (f64::from(speed) / f64::from(MIB) * 100.0).round();
    let told = (hundredths / 100.0 * f64::from(MIB)).round();
    if speed >= MIB && told as i32 == speed { MIB } else { KIB }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_are_told_in_a_unit_that_does_not_round_them() {
        for (speed, unit) in [(10 * KIB, KIB), (MIB, MIB), (3 * MIB / 2, MIB), (5000 * KIB, KIB), (1500 * KIB, KIB)] {
            assert_eq!(unit_for(speed), unit, "{speed}");
        }
    }
}
