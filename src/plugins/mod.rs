pub mod background;
pub mod bambulab;
pub mod clock;
pub mod media;
pub mod registry;
pub mod sysmon;
pub mod weather;
pub mod wow;

#[derive(Debug, Clone, Default)]
pub struct DashboardSnapshot {
    pub clock: clock::ClockState,
    pub sysmon: sysmon::SysmonState,
    pub weather: weather::WeatherState,
    pub media: media::MediaState,
    pub bambulab: bambulab::BambuState,
    pub wow: wow::WowState,
}
