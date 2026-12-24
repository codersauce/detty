//! Tells who is looking, whenever that changes. Stop it with Ctrl+C.
//!
//! An editor wouldn't use a timer, but call `detect_again` on focus and resize.

use std::{thread, time::Duration};

use detty::{Detector, Report};

fn main() {
    let detector = Detector::new();
    let mut report = detector.detect();
    print(&report);
    loop {
        thread::sleep(Duration::from_secs(1));
        if let Some(newer) = detector.detect_again(&report) {
            report = newer;
            print(&report);
        }
    }
}

fn print(report: &Report) {
    let count = report.screens.value().map(Vec::len);
    let count = count.map_or("unknown".into(), |count| count.to_string());
    let locality = report.locality.value();
    let locality = locality.map_or("unknown".into(), ToString::to_string);
    println!("screens: {count}, locality: {locality}");
}
