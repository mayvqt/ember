//! Marketing names of cards whose driver does not give one.

use std::path::Path;

use crate::hwmon::text;

const LIST: &str = "/usr/share/hwdata/pci.ids";

/// None when the list is not installed or is older than the card.
pub fn of(pci_device: &Path) -> Option<String> {
    let vendor = text(&pci_device.join("vendor"))?;
    let device = text(&pci_device.join("device"))?;
    find(&std::fs::read_to_string(LIST).ok()?, &vendor, &device)
}

/// The list puts the name people know in brackets, after the chip's code name.
fn find(list: &str, vendor: &str, device: &str) -> Option<String> {
    let vendor = vendor.trim_start_matches("0x");
    let device = device.trim_start_matches("0x");
    let line = list
        .lines()
        .skip_while(|line| line.strip_prefix(vendor).is_none_or(|rest| !rest.starts_with("  ")))
        .skip(1)
        .take_while(|line| line.starts_with(['\t', '#']))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(device)?.strip_prefix("  "))?;
    let name = line.split_once('[').map_or(line, |(_, rest)| rest.trim_end_matches(']'));
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_vendors_device() {
        let list = "1001  Other\n\t73bf  Wrong\n1002  AMD\n\t73bf  Navi 21 [Radeon RX 6800]\n\
                    \t\t1002 0e3a  Sub\n8086  Intel\n\t56a0  DG2 [Arc A770]\n";
        assert_eq!(find(list, "0x1002", "0x73bf").as_deref(), Some("Radeon RX 6800"));
        assert_eq!(find(list, "0x8086", "0x56a0").as_deref(), Some("Arc A770"));
        assert_eq!(find(list, "0x8086", "0x73bf"), None);
    }
}
