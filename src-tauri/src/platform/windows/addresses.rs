//! This machine's IPv4 addresses, from the IP Helper address table. Unlike a list
//! of network adapters, it has the adapters of VPNs, which have no MAC address.
use std::{
    io,
    mem::{offset_of, size_of},
    net::Ipv4Addr,
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetIpAddrTable, MIB_IPADDRROW_XP as Row, MIB_IPADDR_DELETED, MIB_IPADDR_DISCONNECTED,
        MIB_IPADDR_TRANSIENT,
    },
};

const WORD: usize = size_of::<u32>();

/// Reads the addresses in use from a table laid out as a count followed by rows.
/// Rows past the end of the buffer are ignored.
fn parse_table(table: &[u32]) -> Vec<Ipv4Addr> {
    let count = table.first().copied().unwrap_or_default() as usize;
    table
        .get(1..)
        .unwrap_or_default()
        .as_chunks::<{ size_of::<Row>() / WORD }>()
        .0
        .iter()
        .take(count)
        .filter(|row| {
            // `wType` is the high half of the last word.
            let kind = row[offset_of!(Row, wType) / WORD] >> 16;
            kind & (MIB_IPADDR_DISCONNECTED | MIB_IPADDR_DELETED | MIB_IPADDR_TRANSIENT) == 0
        })
        // In network byte order, so its bytes in memory are already in order.
        .map(|row| Ipv4Addr::from(row[offset_of!(Row, dwAddr) / WORD].to_ne_bytes()))
        .collect()
}

/// Every IPv4 address in use, loopback included. An adapter can appear between
/// the size query and the read, so a table that outgrew the buffer is read again.
pub fn own_addresses() -> io::Result<Vec<Ipv4Addr>> {
    let mut buffer = vec![0u32; 256];
    loop {
        let mut bytes = (buffer.len() * WORD) as u32;
        // SAFETY: `buffer` is writable for `bytes` bytes and aligned for the
        // table, whose fields are at most 32 bits; `bytes` is writable.
        let status = unsafe { GetIpAddrTable(buffer.as_mut_ptr().cast(), &mut bytes, 0) };
        match status {
            NO_ERROR => return Ok(parse_table(&buffer)),
            ERROR_INSUFFICIENT_BUFFER => {
                buffer = vec![0u32; (bytes as usize).div_ceil(WORD) + 64];
            }
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(address: [u8; 4], kind: u32) -> [u32; 6] {
        [u32::from_ne_bytes(address), 1, 0, 0, 0, kind << 16]
    }

    #[test]
    fn addresses_are_read_up_to_the_count_without_the_ones_not_in_use() {
        let mut table = vec![3];
        table.extend(row([192, 168, 1, 20], 1));
        table.extend(row([10, 0, 0, 9], 1 | MIB_IPADDR_DISCONNECTED));
        table.extend(row([100, 101, 102, 103], 1));
        table.extend(row([10, 9, 9, 9], 1));
        let wanted = [
            Ipv4Addr::new(192, 168, 1, 20),
            Ipv4Addr::new(100, 101, 102, 103),
        ];
        assert_eq!(parse_table(&table), wanted);
        assert!(parse_table(&[]).is_empty());
        // A count larger than the buffer can't read past its end.
        assert!(parse_table(&[9, 0, 0]).is_empty());
    }

    #[test]
    fn this_machine_has_its_loopback_address() {
        assert!(own_addresses().unwrap().contains(&Ipv4Addr::LOCALHOST));
    }
}
