//! Connectivity, and the name of the network for those who may know it.

use std::ffi::c_void;

use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Bell, Changed, Watch};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GetNetworkConnectivityHint, NotifyNetworkConnectivityHintChange,
};
use windows::Win32::Networking::NetworkListManager::{
    INetworkListManager, NLM_ENUM_NETWORK_CONNECTED, NetworkListManager,
};
use windows::Win32::Networking::WinSock::{
    NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintInternetAccess,
    NetworkConnectivityLevelHintUnknown,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result as WindowsResult;

use super::{context, failure, refused, ring, with_com};

/// Whether the caller may know the name of the network. A Wi-Fi name tells
/// where somebody is, so it needs its own grant (`system.network.ssid`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkLabel {
    /// The name is not even asked for.
    Withheld,
    /// The user granted `system.network.ssid`.
    Granted,
}

/// The network now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkState {
    /// The internet is reachable.
    pub online: bool,
    /// The name Windows shows for the connected network. Always `None` when
    /// it was withheld.
    pub label: Option<String>,
}

pub(super) fn state(label: NetworkLabel) -> Result<NetworkState, CapabilityError> {
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: a valid out-pointer.
    unsafe { GetNetworkConnectivityHint(&mut hint) }
        .ok()
        .map_err(|error| refused("network state", &error))?;
    if hint.ConnectivityLevel == NetworkConnectivityLevelHintUnknown {
        return Err(failure(
            CapabilityErrorCode::TemporaryUnavailable,
            "Windows does not know the network state",
        ));
    }
    Ok(NetworkState {
        online: hint.ConnectivityLevel == NetworkConnectivityLevelHintInternetAccess,
        label: match label {
            NetworkLabel::Withheld => None,
            NetworkLabel::Granted => {
                with_com(name).map_err(|error| refused("network list", &error))?
            }
        },
    })
}

fn name() -> WindowsResult<Option<String>> {
    // SAFETY: plain COM activation and calls that only read; `next` has room
    // for the one network asked for.
    unsafe {
        let networks: INetworkListManager =
            CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let connected = networks.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)?;
        let mut next = [None];
        connected.Next(&mut next, None)?;
        next[0]
            .take()
            .map(|network| Ok(network.GetName()?.to_string()))
            .transpose()
    }
}

unsafe extern "system" fn network_changed(context: *const c_void, _: NL_NETWORK_CONNECTIVITY_HINT) {
    ring(context);
}

struct Registration(HANDLE);

// SAFETY: the handle may be closed on any thread but the callback's, and
// callbacks do not run Glint's code beyond `ring`.
unsafe impl Send for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: registered by `watch` and closed once.
        let _ = unsafe { CancelMibChangeNotify2(self.0) };
    }
}

pub(super) fn watch(changed: Changed) -> Result<Watch, CapabilityError> {
    let bell = Bell::new(changed)?;
    let mut handle = HANDLE::default();
    // SAFETY: the callback only looks up the number it gets as its context.
    unsafe {
        NotifyNetworkConnectivityHintChange(
            Some(network_changed),
            Some(context(&bell).cast_const()),
            true,
            &mut handle,
        )
    }
    .ok()
    .map_err(|error| refused("network notification", &error))?;
    Ok(Box::new((Registration(handle), bell)))
}
