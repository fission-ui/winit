// Exercise the UIKit-independent policy even on hosts without an iOS simulator.
#[cfg(not(ios_platform))]
#[path = "../src/platform_impl/ios/scene_binding.rs"]
mod scene_binding;
