//! Real Public Domain NASA/ESA Hubble Heritage sample targets served from `/assets/samples/*.fits.gz`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioSample {
    WhirlpoolM51,
    VeilNgc6960,
    EagleM16,
}

impl StudioSample {
    pub const ALL: [Self; 3] = [Self::WhirlpoolM51, Self::VeilNgc6960, Self::EagleM16];

    pub const fn label(self) -> &'static str {
        match self {
            Self::WhirlpoolM51 => "Whirlpool Galaxy (M51)",
            Self::VeilNgc6960 => "Veil Nebula (NGC 6960)",
            Self::EagleM16 => "Eagle Nebula (M16)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::WhirlpoolM51 => "M51 Gal",
            Self::VeilNgc6960 => "Veil Neb",
            Self::EagleM16 => "M16 Eagle",
        }
    }

    pub const fn asset_path(self) -> &'static str {
        match self {
            Self::WhirlpoolM51 => "/assets/samples/m51.fits.gz",
            Self::VeilNgc6960 => "/assets/samples/veil.fits.gz",
            Self::EagleM16 => "/assets/samples/m16.fits.gz",
        }
    }

    pub const fn filename(self) -> &'static str {
        match self {
            Self::WhirlpoolM51 => "m51_whirlpool_hst_acs.fits.gz",
            Self::VeilNgc6960 => "veil_ngc6960_hst_wfc3.fits.gz",
            Self::EagleM16 => "m16_eagle_hst_wfc3.fits.gz",
        }
    }

    pub const fn credit_short(self) -> &'static str {
        match self {
            Self::WhirlpoolM51 => "NASA/ESA HST ACS (M51)",
            Self::VeilNgc6960 => "NASA/ESA HST WFC3 (NGC 6960)",
            Self::EagleM16 => "NASA/ESA HST WFC3 (M16)",
        }
    }

    /// Parses canonical target slugs and legacy aliases from URL query parameters.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn from_url_query(query: &str) -> Option<Self> {
        let trimmed = query.trim_start_matches('?');
        for part in trimmed.split('&') {
            if let Some((k, v)) = part.split_once('=')
                && k.eq_ignore_ascii_case("target")
            {
                return match v.to_ascii_lowercase().as_str() {
                    "m51" | "whirlpool" | "m31" | "andromeda" => Some(Self::WhirlpoolM51),
                    "veil" | "ngc6960" | "rho" => Some(Self::VeilNgc6960),
                    "m16" | "eagle" | "pillars" | "m42" | "orion" => Some(Self::EagleM16),
                    _ => None,
                };
            }
        }
        None
    }
}
