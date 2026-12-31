//! The camera mode on Windows: its own driver has the iPhone, and passes the questions to it.

use std::time::Duration;

use windows::{
    Win32::{
        Devices::PortableDevices::*,
        Foundation::{PROPERTYKEY, REGDB_E_CLASSNOTREG},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
    },
    core::{Error, GUID, HRESULT, Interface, PCWSTR, PWSTR, w},
};

use super::{Ask, DELETE, OK, Who, is_it};

pub const APPLE: &str = "vid_05ac";
const PIECE: u32 = 256 * 1024;
/// When it does not know how much is coming.
const UNKNOWN: u32 = u32::MAX;

/// What Windows needs in each thread that uses it.
struct Com;

impl Com {
    fn start() -> Self {
        // If it cannot, what comes after says why.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub struct Phone {
    device: IPortableDevice,
    // The last one to go away.
    _com: Com,
}

pub fn open(who: &Who) -> Result<Phone, String> {
    let com = Com::start();
    let mut problem = "the iPhone is not plugged in".to_owned();
    for id in devices().map_err(words)? {
        if !id.to_lowercase().contains(APPLE) {
            continue;
        }
        let mut device = match connect(&id) {
            Ok(device) => device,
            Err(e) => {
                problem = words(e);
                continue;
            }
        };
        match is_it(&mut device, who) {
            Ok(true) => return Ok(Phone { device, _com: com }),
            Ok(false) => {}
            Err(e) => problem = e,
        }
    }
    Err(problem)
}

/// The phones and cameras that are plugged in, if `these` says so: what Windows calls them, and their names for people.
pub fn list(these: impl Fn(&str) -> bool) -> Result<Vec<(String, String)>, String> {
    let _com = Com::start();
    let all = devices().map_err(words)?.into_iter();
    let all = all.filter(|id| these(id)).map(|id| {
        let name = name(&id).unwrap_or_default();
        (id, name)
    });
    Ok(all.collect())
}

fn name(id: &str) -> windows::core::Result<String> {
    let manager: IPortableDeviceManager = new(&PortableDeviceManager)?;
    let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let mut name = [0; 256];
    let mut long = name.len() as u32;
    let to = PWSTR(name.as_mut_ptr());
    unsafe { manager.GetDeviceFriendlyName(PCWSTR(id.as_ptr()), to, &mut long)? };
    let long = name.iter().position(|&c| c == 0).unwrap_or(0);
    Ok(String::from_utf16_lossy(&name[..long]))
}

/// The one with that name.
pub fn reach(id: &str) -> Result<Phone, String> {
    let com = Com::start();
    let device = connect(id).map_err(words)?;
    Ok(Phone { device, _com: com })
}

fn words(e: Error) -> String {
    if e.code() == REGDB_E_CLASSNOTREG {
        return "this Windows does not have what is needed for phones. In Settings, search for optional \
                features and add the Media Feature Pack"
            .into();
    }
    e.message()
}

fn new<T: Interface>(what: &GUID) -> windows::core::Result<T> {
    unsafe { CoCreateInstance(what, None, CLSCTX_INPROC_SERVER) }
}

/// Takes the words, that somebody has to free.
fn take(words: PWSTR) -> String {
    if words.is_null() {
        return String::new();
    }
    let taken = String::from_utf16_lossy(unsafe { words.as_wide() });
    unsafe { CoTaskMemFree(Some(words.as_ptr().cast())) };
    taken
}

fn devices() -> windows::core::Result<Vec<String>> {
    let manager: IPortableDeviceManager = new(&PortableDeviceManager)?;
    let mut many = 0;
    unsafe {
        manager.RefreshDeviceList()?;
        manager.GetDevices(std::ptr::null_mut(), &mut many)?;
    }
    if many == 0 {
        return Ok(vec![]);
    }
    let mut all = vec![PWSTR::null(); many as usize];
    unsafe { manager.GetDevices(all.as_mut_ptr(), &mut many)? };
    Ok(all.into_iter().map(take).collect())
}

fn connect(id: &str) -> windows::core::Result<IPortableDevice> {
    let us: IPortableDeviceValues = new(&PortableDeviceValues)?;
    let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let device: IPortableDevice = new(&PortableDeviceFTM)?;
    unsafe {
        us.SetStringValue(&WPD_CLIENT_NAME, w!("PhoneDiskGrid"))?;
        us.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)?;
        us.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0)?;
        us.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)?;
        device.Open(PCWSTR(id.as_ptr()), &us)?;
    }
    Ok(device)
}

/// An order for the driver, with what `fill` puts in it. An error if the driver could not do it.
fn order(
    device: &IPortableDevice,
    what: &PROPERTYKEY,
    fill: impl FnOnce(&IPortableDeviceValues) -> windows::core::Result<()>,
) -> windows::core::Result<IPortableDeviceValues> {
    let order: IPortableDeviceValues = new(&PortableDeviceValues)?;
    unsafe {
        order.SetGuidValue(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY, &what.fmtid)?;
        order.SetUnsignedIntegerValue(&WPD_PROPERTY_COMMON_COMMAND_ID, what.pid)?;
        fill(&order)?;
        let done = device.SendCommand(0, &order)?;
        let how: HRESULT = done.GetErrorValue(&WPD_PROPERTY_COMMON_HRESULT)?;
        how.ok()?;
        Ok(done)
    }
}

/// All the data of a question. It has to be read whole, or the driver and the iPhone stop understanding each other.
fn read(device: &IPortableDevice, turn: PCWSTR, total: u32) -> windows::core::Result<Vec<u8>> {
    let mut data = vec![];
    loop {
        let left = total - data.len() as u32;
        if left == 0 {
            return Ok(data);
        }
        let size = left.min(PIECE);
        let room = vec![0; size as usize];
        let done = order(device, &WPD_COMMAND_MTP_EXT_READ_DATA, |o| unsafe {
            o.SetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, turn)?;
            o.SetBufferValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &room)?;
            o.SetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ, size)
        })?;
        let (mut bytes, mut many) = (std::ptr::null_mut(), 0);
        let came = unsafe {
            done.GetBufferValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &mut bytes, &mut many)?;
            // The buffer can be bigger than what came.
            let came = done.GetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ);
            came.unwrap_or(many).min(many).min(size)
        };
        if !bytes.is_null() {
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, came as usize) });
            unsafe { CoTaskMemFree(Some(bytes.cast_const().cast())) };
        }
        if came == 0 || (total == UNKNOWN && came < size) {
            return Ok(data);
        }
    }
}

fn question(
    device: &IPortableDevice,
    what: u16,
    about: &[u32],
) -> windows::core::Result<(u16, Vec<u8>)> {
    let brings = what != DELETE;
    let how = if brings {
        &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ
    } else {
        &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITHOUT_DATA_PHASE
    };
    let done = order(device, how, |o| unsafe {
        let all: IPortableDevicePropVariantCollection = new(&PortableDevicePropVariantCollection)?;
        for &one in about {
            all.Add(&one.into())?;
        }
        o.SetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_OPERATION_CODE, what.into())?;
        o.SetIPortableDevicePropVariantCollectionValue(&WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS, &all)
    })?;
    let answer = |done: &IPortableDeviceValues| unsafe {
        let code = done.GetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE)?;
        Ok::<_, Error>(code as u16)
    };
    if !brings {
        return Ok((answer(&done)?, vec![]));
    }
    let turn = take(unsafe { done.GetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT)? });
    let turn: Vec<u16> = turn.encode_utf16().chain([0]).collect();
    let turn = PCWSTR(turn.as_ptr());
    let total =
        unsafe { done.GetUnsignedIntegerValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE) };
    let data = total.and_then(|total| read(device, turn, total));
    // Always, or the driver keeps waiting.
    let done = order(device, &WPD_COMMAND_MTP_EXT_END_DATA_TRANSFER, |o| unsafe {
        o.SetStringValue(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, turn)
    })?;
    match answer(&done)? {
        OK => Ok((OK, data?)),
        // Nothing comes with a no.
        other => Ok((other, data.unwrap_or_default())),
    }
}

impl Ask for IPortableDevice {
    /// How long to wait is up to the driver.
    fn ask(&mut self, what: u16, about: &[u32], _: Duration) -> Result<(u16, Vec<u8>), String> {
        question(self, what, about).map_err(words)
    }
}

impl Ask for Phone {
    fn ask(&mut self, what: u16, about: &[u32], wait: Duration) -> Result<(u16, Vec<u8>), String> {
        self.device.ask(what, about, wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without any iPhone: Windows has all that is needed, and nothing is taken for an iPhone.
    #[test]
    fn asks_windows_for_its_phones() {
        let _com = Com::start();
        match devices() {
            Ok(all) => println!("{} devices", all.len()),
            Err(e) => println!("{}: {}", e.code(), words(e.clone())),
        }
        let nobody = Who {
            udid: "00008000-0000000000000000".into(),
            serial: "NOBODY".into(),
        };
        assert!(open(&nobody).is_err());
        let order: windows::core::Result<IPortableDeviceValues> = new(&PortableDeviceValues);
        if let Ok(order) = order {
            let all: IPortableDevicePropVariantCollection =
                new(&PortableDevicePropVariantCollection).unwrap();
            let mut many = 0;
            unsafe {
                all.Add(&7u32.into()).unwrap();
                all.Add(&u32::MAX.into()).unwrap();
                all.GetCount(&raw mut many).unwrap();
                order.SetStringValue(&WPD_CLIENT_NAME, w!("áé")).unwrap();
                assert_eq!(take(order.GetStringValue(&WPD_CLIENT_NAME).unwrap()), "áé");
            }
            assert_eq!(many, 2);
        }
    }
}
