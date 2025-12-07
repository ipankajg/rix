use std::process::Command;

fn main() {
    // Get build date
    let date_output = Command::new("date")
        .arg("+%b %d %Y")
        .output()
        .expect("Failed to get date");
    let build_date = String::from_utf8_lossy(&date_output.stdout)
        .trim()
        .to_string();

    // Get build time
    let time_output = Command::new("date")
        .arg("+%H:%M:%S")
        .output()
        .expect("Failed to get time");
    let build_time = String::from_utf8_lossy(&time_output.stdout)
        .trim()
        .to_string();

    println!("cargo:rustc-env=BUILD_DATE={}", build_date);
    println!("cargo:rustc-env=BUILD_TIME={}", build_time);

    // Re-run build script if source changes
    println!("cargo:rerun-if-changed=src/lib.rs");
}
