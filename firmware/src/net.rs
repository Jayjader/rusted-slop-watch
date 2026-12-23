use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sntp::{EspSntp, SyncStatus};
use esp_idf_svc::sys as esp_sys;
use esp_idf_svc::sys::EspError;
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi};
use std::time::{Duration, Instant};

// Build-time config: export in shell before compiling
const SSID: &str = env!("WATCHY_WIFI_SSID");
const PASSWORD: &str = env!("WATCHY_WIFI_PASSWORD");

const SNTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Brings Wi-Fi up, runs `f`, and takes Wi-Fi down again no matter what happened.
///
/// Nothing in here may panic: a panic resets the chip, which wipes the retry timestamps
/// and would turn a Wi-Fi problem into a battery-draining boot loop.
pub fn with_wifi<T>(modem: Modem, f: impl FnOnce() -> Result<T, EspError>) -> Result<T, EspError> {
    let sysloop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;
    let mut wifi = BlockingWifi::wrap(EspWifi::new(modem, sysloop.clone(), Some(nvs))?, sysloop)?;
    let result = connect(&mut wifi).and_then(|()| f());
    if let Err(e) = wifi.stop() {
        log::warn!("wifi stop failed: {e}");
    }
    result
}

fn connect(wifi: &mut BlockingWifi<EspWifi<'_>>) -> Result<(), EspError> {
    let too_long = |_| EspError::from_infallible::<{ esp_sys::ESP_ERR_INVALID_ARG }>();
    wifi.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: SSID.try_into().map_err(too_long)?,
        password: PASSWORD.try_into().map_err(too_long)?,
        auth_method: if PASSWORD.is_empty() {
            AuthMethod::None
        } else {
            AuthMethod::WPA2Personal
        },
        ..Default::default()
    }))?;

    wifi.start()?;
    wifi.connect()?;
    wifi.wait_netif_up()?; // DHCP done

    let (free, largest) = unsafe {
        (
            esp_sys::esp_get_free_heap_size(),
            esp_sys::heap_caps_get_largest_free_block(esp_sys::MALLOC_CAP_8BIT),
        )
    };
    log::info!("wifi up; free heap: {free}, largest block: {largest}");
    Ok(())
}

// Sets the ESP32 system clock (UTC) from pool.ntp.org. Wi-Fi must be up.
pub fn sntp_sync() -> Result<(), EspError> {
    let sntp = EspSntp::new_default()?;
    let started = Instant::now();
    // Don't test SystemTime for a plausible date instead: it survives deep sleep
    while sntp.get_sync_status() != SyncStatus::Completed {
        if started.elapsed() > SNTP_TIMEOUT {
            return Err(EspError::from_infallible::<{ esp_sys::ESP_ERR_TIMEOUT }>());
        }
        FreeRtos::delay_ms(100);
    }
    Ok(())
}
