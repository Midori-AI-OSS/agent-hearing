use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolutionTier {
    Mini,
    Low,
    Mid,
    High,
}

impl ResolutionTier {
    pub const ORDER_DESC: [Self; 4] = [Self::High, Self::Mid, Self::Low, Self::Mini];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mini => "mini",
            Self::Low => "low",
            Self::Mid => "mid",
            Self::High => "high",
        }
    }

    pub fn asr_model(&self) -> &'static str {
        match self {
            Self::Mini => "tiny",
            Self::Low => "small",
            Self::Mid => "medium",
            Self::High => "large-v3",
        }
    }

    pub fn rank(&self) -> i32 {
        match self {
            Self::Mini => 0,
            Self::Low => 1,
            Self::Mid => 2,
            Self::High => 3,
        }
    }

    pub fn rerun_hint(&self) -> String {
        format!(
            "Rerun `transcribe --resolution {}` for this input.",
            self.as_str()
        )
    }
}

impl fmt::Display for ResolutionTier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for ResolutionTier {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "mini" => Ok(Self::Mini),
            "low" => Ok(Self::Low),
            "mid" => Ok(Self::Mid),
            "high" => Ok(Self::High),
            _ => Err(format!("unsupported resolution tier: {value}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ResolutionTier;

    #[test]
    fn resolution_contract_matches_spec() {
        let tiers = [
            (ResolutionTier::Mini, "mini", "tiny", 0),
            (ResolutionTier::Low, "low", "small", 1),
            (ResolutionTier::Mid, "mid", "medium", 2),
            (ResolutionTier::High, "high", "large-v3", 3),
        ];
        assert_eq!(tiers.len(), ResolutionTier::ORDER_DESC.len());
        for (tier, name, model, rank) in tiers {
            assert_eq!(tier.as_str(), name);
            assert_eq!(tier.to_string(), name);
            assert_eq!(tier.asr_model(), model);
            assert_eq!(tier.rank(), rank);
        }
        assert_eq!(
            ResolutionTier::ORDER_DESC,
            [
                ResolutionTier::High,
                ResolutionTier::Mid,
                ResolutionTier::Low,
                ResolutionTier::Mini
            ]
        );
    }
}
