use esp_idf_svc::sys as esp_sys;

pub(crate) fn log_heap(stage: &str) {
    let (free, largest) = unsafe {
        (
            esp_sys::esp_get_free_heap_size(),
            esp_sys::heap_caps_get_largest_free_block(esp_sys::MALLOC_CAP_8BIT),
        )
    };
    log::info!("{stage}: free heap {free}, largest block {largest}");
}
