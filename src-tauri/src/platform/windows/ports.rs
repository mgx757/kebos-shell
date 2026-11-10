//! `PortScanner` on Windows: the IP Helper listener tables.
use crate::platform::{Listener, PortScanner};
use std::{
    io,
    mem::{offset_of, size_of},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID as Row6, MIB_TCPROW_OWNER_PID as Row4,
        TCP_TABLE_OWNER_PID_LISTENER,
    },
};

pub struct TcpTable;

/// Reads rows from a table laid out as a count followed by rows of `u32`s.
/// Rows past the end of the buffer are ignored.
fn parse_rows(table: &[u32], row: usize, port_at: usize, pid_at: usize) -> Vec<Listener> {
    let count = table.first().copied().unwrap_or_default() as usize;
    table
        .get(1..)
        .unwrap_or_default()
        .chunks_exact(row)
        .take(count)
        .map(|row| Listener {
            // The port is in network byte order, in the low 16 bits.
            port: u16::from_be(row[port_at] as u16),
            pid: row[pid_at],
        })
        .collect()
}

impl PortScanner for TcpTable {
    fn listening(&self) -> io::Result<Vec<Listener>> {
        listeners()
    }
}

/// Every listening TCP socket on the machine, IPv4 and IPv6.
fn listeners() -> io::Result<Vec<Listener>> {
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    let word = size_of::<u32>();
    let mut found = parse_rows(
        &read_table(AF_INET)?,
        size_of::<Row4>() / word,
        offset_of!(Row4, dwLocalPort) / word,
        offset_of!(Row4, dwOwningPid) / word,
    );
    found.extend(parse_rows(
        &read_table(AF_INET6)?,
        size_of::<Row6>() / word,
        offset_of!(Row6, dwLocalPort) / word,
        offset_of!(Row6, dwOwningPid) / word,
    ));
    Ok(found)
}

/// One family's listener table. Sockets can open between the size query and
/// the read, so a table that outgrew the buffer is read again.
fn read_table(family: u32) -> io::Result<Vec<u32>> {
    let mut buffer = vec![0u32; 1024];
    loop {
        let mut bytes = (buffer.len() * size_of::<u32>()) as u32;
        // SAFETY: `buffer` is writable for `bytes` bytes and aligned for the
        // table, whose fields are all 32 bits or byte arrays; `bytes` is writable.
        let status = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut bytes,
                0,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match status {
            NO_ERROR => return Ok(buffer),
            ERROR_INSUFFICIENT_BUFFER => {
                buffer = vec![0u32; (bytes as usize).div_ceil(size_of::<u32>()) + 256];
            }
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(port: u16, pid: u32) -> Listener {
        Listener { port, pid }
    }

    #[test]
    fn rows_are_read_up_to_the_count_with_the_port_in_network_order() {
        let port = |number: u16| u32::from(number.to_be());
        let table = [2, 9, port(5173), 111, 9, port(8080), 222, 9, port(1), 333];
        assert_eq!(parse_rows(&table, 3, 1, 2), [at(5173, 111), at(8080, 222)]);
        assert!(parse_rows(&[], 3, 1, 2).is_empty());
        // A count larger than the buffer can't read past its end.
        assert_eq!(parse_rows(&[9, 0, port(80), 7], 3, 1, 2), [at(80, 7)]);
    }
}
