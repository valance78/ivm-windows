use crate::device::{DeviceCategory, DeviceProfile, Orientation};

fn phone(
    id: &str,
    name: &str,
    w: u32,
    h: u32,
    logical_w: u32,
    logical_h: u32,
    pixel_ratio: f32,
    inches: f32,
    top: u32,
    cutout: &str,
    simctl: &str,
) -> DeviceProfile {
    DeviceProfile {
        id: id.into(),
        name: name.into(),
        category: DeviceCategory::IPhone,
        screen_width: w,
        screen_height: h,
        logical_width: logical_w,
        logical_height: logical_h,
        pixel_ratio,
        default_orientation: Orientation::Portrait,
        screen_size_inches: inches,
        safe_area_top: top,
        safe_area_bottom: 34,
        safe_area_left: 0,
        safe_area_right: 0,
        display_shape: "rounded rectangle".into(),
        cutout: cutout.into(),
        simctl_device_type: Some(format!("com.apple.CoreSimulator.SimDeviceType.{simctl}")),
        notes: "Visual profile. The remote simulator uses the Xcode device type when available.".into(),
    }
}

fn ipad(
    id: &str,
    name: &str,
    w: u32,
    h: u32,
    logical_w: u32,
    logical_h: u32,
    inches: f32,
    simctl: &str,
) -> DeviceProfile {
    DeviceProfile {
        id: id.into(),
        name: name.into(),
        category: DeviceCategory::IPad,
        screen_width: w,
        screen_height: h,
        logical_width: logical_w,
        logical_height: logical_h,
        pixel_ratio: 2.0,
        default_orientation: Orientation::Portrait,
        screen_size_inches: inches,
        safe_area_top: 24,
        safe_area_bottom: 20,
        safe_area_left: 0,
        safe_area_right: 0,
        display_shape: "rounded rectangle".into(),
        cutout: "none".into(),
        simctl_device_type: Some(format!("com.apple.CoreSimulator.SimDeviceType.{simctl}")),
        notes: "Visual profile. The remote simulator uses the Xcode device type when available.".into(),
    }
}

/// Built-in visual hardware profiles.
///
/// Display specifications are taken from Apple's published technical
/// specifications for each model. They are visual profiles only and are never
/// presented as proof that hardware is emulated.
pub fn profiles() -> Vec<DeviceProfile> {
    vec![
        DeviceProfile {
            id: "iphone-se-3".into(),
            name: "iPhone SE (3rd generation)".into(),
            category: DeviceCategory::IPhone,
            screen_width: 750,
            screen_height: 1334,
            logical_width: 375,
            logical_height: 667,
            pixel_ratio: 2.0,
            default_orientation: Orientation::Portrait,
            screen_size_inches: 4.7,
            safe_area_top: 20,
            safe_area_bottom: 0,
            safe_area_left: 0,
            safe_area_right: 0,
            display_shape: "rectangle with rounded corners".into(),
            cutout: "none (home button)".into(),
            simctl_device_type: Some("com.apple.CoreSimulator.SimDeviceType.iPhone-SE-3rd-generation".into()),
            notes: "Visual profile. The remote simulator uses the Xcode device type when available.".into(),
        },
        DeviceProfile {
            simctl_device_type: Some("com.apple.CoreSimulator.SimDeviceType.iPhone-SE-3rd-generation".into()),
            ..phone("iphone-se", "iPhone SE", 750, 1334, 375, 667, 2.0, 4.0, 20, "none (home button)", "iPhone-SE")
        },
        phone("iphone-11", "iPhone 11", 828, 1792, 414, 896, 2.0, 6.1, 48, "notch", "iPhone-11"),
        phone("iphone-12", "iPhone 12", 1170, 2532, 390, 844, 3.0, 6.1, 47, "notch", "iPhone-12"),
        phone("iphone-13", "iPhone 13", 1170, 2532, 390, 844, 3.0, 6.1, 47, "notch", "iPhone-13"),
        phone("iphone-14", "iPhone 14", 1170, 2532, 390, 844, 3.0, 6.1, 47, "notch", "iPhone-14"),
        phone("iphone-14-pro", "iPhone 14 Pro", 1179, 2556, 393, 852, 3.0, 6.1, 59, "dynamic_island", "iPhone-14-Pro"),
        phone("iphone-15", "iPhone 15", 1179, 2556, 393, 852, 3.0, 6.1, 59, "dynamic_island", "iPhone-15"),
        phone("iphone-15-pro", "iPhone 15 Pro", 1179, 2556, 393, 852, 3.0, 6.1, 59, "dynamic_island", "iPhone-15-Pro"),
        phone("iphone-15-pro-max", "iPhone 15 Pro Max", 1290, 2796, 430, 932, 3.0, 6.7, 59, "dynamic_island", "iPhone-15-Pro-Max"),
        phone("iphone-16", "iPhone 16", 1179, 2556, 393, 852, 3.0, 6.1, 59, "dynamic_island", "iPhone-16"),
        phone("iphone-16-pro", "iPhone 16 Pro", 1206, 2622, 402, 874, 3.0, 6.3, 62, "dynamic_island", "iPhone-16-Pro"),
        phone("iphone-16-pro-max", "iPhone 16 Pro Max", 1320, 2868, 440, 956, 3.0, 6.9, 62, "dynamic_island", "iPhone-16-Pro-Max"),
        ipad("ipad-10", "iPad (10th generation)", 1640, 2360, 820, 1180, 10.9, "iPad-10th-generation"),
        ipad("ipad-air-11-m2", "iPad Air 11-inch (M2)", 1640, 2360, 820, 1180, 10.9, "iPad-Air-11-inch-M2"),
        ipad("ipad-pro-11-m4", "iPad Pro 11-inch (M4)", 1668, 2420, 834, 1210, 11.0, "iPad-Pro-11-inch-M4"),
        DeviceProfile {
            id: "custom".into(),
            name: "Custom Device".into(),
            category: DeviceCategory::Custom,
            screen_width: 0,
            screen_height: 0,
            logical_width: 0,
            logical_height: 0,
            pixel_ratio: 0.0,
            default_orientation: Orientation::Portrait,
            screen_size_inches: 0.0,
            safe_area_top: 0,
            safe_area_bottom: 0,
            safe_area_left: 0,
            safe_area_right: 0,
            display_shape: "defined by runtime".into(),
            cutout: "none".into(),
            simctl_device_type: None,
            notes: "Visual profile without fixed hardware. Remote Xcode creation needs a concrete Xcode device type, so choose a model profile for Remote Xcode.".into(),
        },
    ]
}

pub fn find_profile(id: &str) -> Option<DeviceProfile> {
    profiles().into_iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_profiles_have_unique_ids_and_sane_geometry() {
        let list = profiles();
        let mut ids = std::collections::BTreeSet::new();
        for profile in &list {
            assert!(ids.insert(profile.id.clone()), "duplicate profile id {}", profile.id);
            assert!(!profile.name.is_empty());
            if profile.id != "custom" {
                assert_eq!(
                    profile.screen_width,
                    (profile.logical_width as f32 * profile.pixel_ratio) as u32,
                    "pixel width mismatch for {}",
                    profile.id
                );
                assert_eq!(
                    profile.screen_height,
                    (profile.logical_height as f32 * profile.pixel_ratio) as u32,
                    "pixel height mismatch for {}",
                    profile.id
                );
            }
        }
    }

    #[test]
    fn required_models_are_present() {
        for name in [
            "iPhone SE",
            "iPhone 11",
            "iPhone 12",
            "iPhone 13",
            "iPhone 14",
            "iPhone 14 Pro",
            "iPhone 15",
            "iPhone 15 Pro",
            "iPhone 15 Pro Max",
            "iPhone 16",
            "iPhone 16 Pro",
            "iPhone 16 Pro Max",
            "iPad (10th generation)",
            "iPad Air 11-inch (M2)",
            "iPad Pro 11-inch (M4)",
        ] {
            assert!(
                profiles().iter().any(|p| p.name == name),
                "missing profile {name}"
            );
        }
    }
}
