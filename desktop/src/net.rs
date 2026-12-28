//! This PC's networks: where to look for the phone, and keeping the internet off its cable.

use crate::Res;
use crate::settings::Link;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PCWSTR, w};

/// One of this PC's addresses.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub ip: Ipv4Addr,
    broadcast: Ipv4Addr,
    pub(crate) index: u32,
    /// In a USB port: a tethered phone, or an ordinary network adapter, but not for Wi-Fi.
    pub usb: bool,
    /// Who gave out the address. A tethered phone does that itself.
    dhcp: Option<Ipv4Addr>,
    /// Windows may send its own internet traffic here.
    internet: bool,
}

/// The cable to the connected phone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cable {
    pub(crate) index: u32,
    pub internet: bool,
}

/// Set by Windows whenever an address comes or goes.
pub static CHANGED: AtomicBool = AtomicBool::new(false);

pub fn watch() {
    unsafe extern "system" fn changed(
        _: *const c_void,
        _: *const MIB_UNICASTIPADDRESS_ROW,
        _: MIB_NOTIFICATION_TYPE,
    ) {
        CHANGED.store(true, SeqCst);
    }
    let mut handle = HANDLE::default(); // never cancelled: it lasts as long as the app
    // If it fails, a new cable is noticed at the next connection.
    let _ =
        unsafe { NotifyUnicastIpAddressChange(AF_INET, Some(changed), None, false, &mut handle) };
}

pub fn networks() -> Vec<Network> {
    let mut size = 32 * 1024u32;
    let mut out = vec![];
    // The size can grow between two calls, so try a few times.
    for _ in 0..3 {
        let mut memory = vec![0u64; size.div_ceil(8) as usize];
        let first = memory.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
        let error =
            unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(first), &mut size) };
        if error == ERROR_BUFFER_OVERFLOW.0 {
            continue; // `size` now holds what is needed
        }
        if error != 0 {
            break;
        }
        let mut adapter = first.cast_const();
        // SAFETY: Windows filled `memory` with these linked lists, and it is still alive.
        while let Some(a) = unsafe { adapter.as_ref() } {
            adapter = a.Next;
            if a.OperStatus != IfOperStatusUp {
                continue;
            }
            let index = unsafe { a.Anonymous1.Anonymous.IfIndex };
            let mut usb = None; // looked up once, and only if there is an address
            let mut unicast = a.FirstUnicastAddress.cast_const();
            while let Some(u) = unsafe { unicast.as_ref() } {
                unicast = u.Next;
                let Some(ip) = (unsafe { v4(&u.Address) }).filter(|ip| !ip.is_loopback()) else {
                    continue;
                };
                let usb = *usb.get_or_insert_with(|| {
                    a.IfType != IF_TYPE_IEEE80211 && is_usb(unsafe { a.AdapterName.to_string() })
                });
                out.push(Network {
                    ip,
                    broadcast: broadcast(ip, u.OnLinkPrefixLength),
                    index,
                    usb,
                    dhcp: unsafe { v4(&a.Dhcpv4Server) },
                    internet: usb
                        && (asks_names(a)
                            || [AF_INET, AF_INET6].iter().any(|f| may_route(index, *f))),
                });
            }
        }
        break;
    }
    out
}

/// Whether Windows looks up names here. Its own address as the server means it doesn't.
fn asks_names(a: &IP_ADAPTER_ADDRESSES_LH) -> bool {
    let mut server = a.FirstDnsServerAddress.cast_const();
    // SAFETY: part of the same memory as `a`.
    while let Some(s) = unsafe { server.as_ref() } {
        if unsafe { v4(&s.Address) }.is_none_or(|ip| !ip.is_loopback()) {
            return true;
        }
        server = s.Next;
    }
    false
}

/// SAFETY: `address` must be as Windows filled it in.
unsafe fn v4(address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    let at = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() }?;
    (at.sin_family == AF_INET)
        .then(|| Ipv4Addr::from(unsafe { at.sin_addr.S_un.S_addr }.to_ne_bytes()))
}

fn broadcast(ip: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(ip) | u32::MAX.checked_shr(prefix as u32).unwrap_or(0))
}

fn is_usb(adapter: Result<String, std::string::FromUtf8Error>) -> bool {
    let Ok(guid) = adapter else { return false };
    let key = HSTRING::from(format!(
        r"SYSTEM\CurrentControlSet\Control\Network\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\{guid}\Connection"
    ));
    let mut text = [0u16; 256];
    let mut size = size_of_val(&text) as u32;
    let (to, name) = (Some(text.as_mut_ptr().cast()), w!("PnPInstanceID"));
    let found = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            name,
            RRF_RT_REG_SZ,
            None,
            to,
            Some(&mut size),
        )
    };
    found.is_ok() && String::from_utf16_lossy(&text).starts_with("USB\\")
}

/// Whether Windows may use this adapter's way to the internet.
fn may_route(index: u32, family: ADDRESS_FAMILY) -> bool {
    let mut row = MIB_IPINTERFACE_ROW {
        Family: family,
        InterfaceIndex: index,
        ..Default::default()
    };
    let known = unsafe { GetIpInterfaceEntry(&mut row) }.is_ok(); // else that family is off
    known && !row.DisableDefaultRoutes
}

/// Where to look for the phone. The first answer counts, so the cable comes first; it is also faster.
pub fn targets(networks: &[Network], link: Link) -> Vec<SocketAddr> {
    let mut wanted: Vec<_> = networks
        .iter()
        .filter(|n| match link {
            Link::Auto => true,
            Link::Cable => n.usb,
            Link::Wifi => !n.usb,
        })
        .collect();
    wanted.sort_by_key(|n| !n.usb);
    wanted
        .iter()
        .map(|n| (n.broadcast, phonecam_core::PORT).into())
        .collect()
}

/// The phones at the other end of a cable, paired or not: each gave out the address there.
pub fn tethered(networks: &[Network]) -> Vec<SocketAddr> {
    let usb = networks.iter().filter(|n| n.usb);
    usb.filter_map(|n| Some((n.dhcp?, phonecam_core::PORT).into()))
        .collect()
}

/// Whether a phone is plugged in, with or without tethering, as far as Windows shows it: as a
/// place for files, or for programs that make apps.
pub fn plugged() -> bool {
    [
        w!("{EEC5AD98-8080-425F-922A-DABF3DE3F69A}"),
        w!("{3F966BD9-FA04-4EC5-991C-D326973B5128}"),
    ]
    .into_iter()
    .any(|class| {
        let mut list = [0u16; 8192];
        let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
        let known = unsafe { CM_Get_Device_ID_ListW(class, &mut list, flags) } == CR_SUCCESS;
        // Memory sticks are places for files too, but not directly on USB.
        let mut names = list.split(|c| *c == 0);
        known && names.any(|n| String::from_utf16_lossy(n).starts_with("USB\\"))
    })
}

/// The cable to this phone. None if it is connected in another way.
pub fn cable(networks: &[Network], phone: IpAddr) -> Option<Cable> {
    let by = |n: &&Network| n.usb && n.dhcp.is_some_and(|dhcp| phone == dhcp);
    networks.iter().find(by).map(|n| Cable {
        index: n.index,
        internet: n.internet,
    })
}

/// Allows or stops Windows using the phone's internet, for this phone, until changed again.
/// Windows asks the user for permission first. The link between the two stays as it is.
pub fn allow_internet(cable: Cable, allow: bool) -> Res<()> {
    let mut folder = [0; MAX_PATH as usize];
    let length = unsafe { GetSystemDirectoryW(Some(&mut folder)) } as usize;
    let folder = String::from_utf16_lossy(&folder[..length]);
    // Full paths: this runs as administrator, and must not pick up anyone else's program.
    let line = HSTRING::from(format!(
        "/d /s /c \"{}\"",
        commands(&folder, cable.index, allow)
    ));
    let (program, folder) = (
        HSTRING::from(format!(r"{folder}\cmd.exe")),
        HSTRING::from(folder),
    );
    let mut run = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: 0, // hidden
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut run)?;
        WaitForSingleObject(run.hProcess, 20_000);
        let _ = CloseHandle(run.hProcess);
    }
    Ok(())
}

/// No route to the internet and no name lookups, which the phone would pass on.
fn commands(folder: &str, index: u32, allow: bool) -> String {
    let (ignore, discover) = if allow {
        ("disabled", "enabled")
    } else {
        ("enabled", "disabled")
    };
    let names = if allow {
        "source=dhcp".to_string()
    } else {
        // An empty list would mean the phone again. Nothing answers here, so Windows asks elsewhere.
        "source=static address=127.0.0.1 register=none validate=no".to_string()
    };
    [
        format!("ipv4 set interface {index} ignoredefaultroutes={ignore}"),
        format!("ipv4 set dnsservers name={index} {names}"),
        format!(
            "ipv6 set interface {index} ignoredefaultroutes={ignore} routerdiscovery={discover}"
        ),
    ]
    .map(|c| format!(r"{folder}\netsh.exe interface {c}"))
    .join(" & ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_address() {
        let ip = Ipv4Addr::new(192, 168, 42, 7);
        assert_eq!(broadcast(ip, 24), Ipv4Addr::new(192, 168, 42, 255));
        assert_eq!(broadcast(ip, 20), Ipv4Addr::new(192, 168, 47, 255));
        assert_eq!(broadcast(ip, 32), ip);
    }

    #[test]
    fn the_cable_comes_first() {
        let network = |last, usb| Network {
            ip: Ipv4Addr::new(10, 0, last, 5),
            broadcast: Ipv4Addr::new(10, 0, last, 255),
            index: last as u32,
            usb,
            dhcp: Some(Ipv4Addr::new(10, 0, last, 1)),
            internet: true,
        };
        let (home, phone) = (network(1, false), network(2, true));
        let both = [home.clone(), phone];
        let to = |last| SocketAddr::from(([10, 0, last, 255], phonecam_core::PORT));
        let home = [home];
        assert_eq!(targets(&both, Link::Auto), [to(2), to(1)]);
        assert_eq!(targets(&home, Link::Auto), [to(1)]);
        assert_eq!(targets(&both, Link::Cable), [to(2)]);
        assert_eq!(targets(&both, Link::Wifi), [to(1)]);
        assert_eq!(targets(&home, Link::Cable), []);
        assert_eq!(tethered(&home), []);
        let at = SocketAddr::from(([10, 0, 2, 1], phonecam_core::PORT));
        assert_eq!(tethered(&both), [at]);

        let at = |last, host| IpAddr::from([10, 0, last, host]);
        assert_eq!(cable(&both, at(2, 1)).unwrap().index, 2);
        assert_eq!(cable(&both, at(2, 9)), None); // a USB adapter that is no phone
        assert_eq!(cable(&both, at(1, 1)), None);
    }

    #[test]
    fn this_pc_has_a_network() {
        assert!(networks().iter().any(|n| !n.usb && !n.internet));
    }
}
