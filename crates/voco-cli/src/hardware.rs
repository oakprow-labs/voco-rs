use std::env::{self, consts};
use std::fs;
use std::num::NonZeroUsize;
use std::process::Command;
use std::thread::available_parallelism;

/// The CPU and the system that this runs on, for the label of a report.
pub(crate) fn label() -> String {
    let cpu = cpu().unwrap_or_else(|| "unknown CPU".into());
    let count = available_parallelism().map_or(1, NonZeroUsize::get);
    let plural = if count == 1 { "" } else { "s" };
    let (system, arch) = (consts::OS, consts::ARCH);
    format!("{cpu}, {count} logical CPU{plural}, {system} {arch}")
}

fn cpu() -> Option<String> {
    let name = if cfg!(target_os = "linux") {
        model_name(&fs::read_to_string("/proc/cpuinfo").ok()?)?.to_owned()
    } else if cfg!(target_os = "macos") {
        let sysctl = Command::new("/usr/sbin/sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output();
        String::from_utf8(sysctl.ok()?.stdout).ok()?
    } else {
        // Windows sets it.
        env::var("PROCESSOR_IDENTIFIER").ok()?
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name in the text of `/proc/cpuinfo`. Linux gives none on most ARM machines.
fn model_name(cpuinfo: &str) -> Option<&str> {
    let mut entries = cpuinfo.lines().filter_map(|line| line.split_once(':'));
    entries.find_map(|(key, value)| (key.trim() == "model name").then(|| value.trim()))
}

#[cfg(test)]
mod tests {
    use super::model_name;

    #[test]
    fn the_cpu_is_named_as_linux_names_it() {
        let x86 = "processor\t: 0\nmodel\t\t: 2\nmodel name\t: AMD EPYC 9R45\nstepping\t: 1\n\n\
                   processor\t: 1\nmodel name\t: Another\n";
        assert_eq!(model_name(x86), Some("AMD EPYC 9R45"));
        let arm = "processor\t: 0\nBogoMIPS\t: 108.00\nCPU part\t: 0xd0b\n";
        assert_eq!(model_name(arm), None);
        assert_eq!(model_name(""), None);
    }
}
