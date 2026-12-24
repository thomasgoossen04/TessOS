//! Which Vulkan device to open: the one on the compositor's GPU for a device that draws to
//! windows, then the one `PowerPreference` asks for.

use crate::device::{AdapterKind, PowerPreference};
use crate::window::DrmNode;

/// The GPU a device that draws to windows has to reach.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(crate) compositor: DrmNode,
    /// Refuse devices that may not reach it.
    pub(crate) strict: bool,
}

/// How likely the compositor accepts what a device draws, least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reach {
    /// Hardware on another GPU.
    Elsewhere,
    /// A software device, which presents through shared memory, but slowly.
    Software,
    /// The driver doesn't say which GPU the device is.
    Unknown,
    Compositor,
}

/// `drm` holds the device's kernel nodes, `None` when the driver doesn't report them.
pub(super) fn reach(
    compositor: DrmNode,
    kind: AdapterKind,
    drm: Option<[Option<DrmNode>; 2]>,
) -> Reach {
    match drm {
        Some(nodes) if nodes.contains(&Some(compositor)) => Reach::Compositor,
        _ if kind == AdapterKind::Cpu => Reach::Software,
        Some(_) => Reach::Elsewhere,
        None => Reach::Unknown,
    }
}

/// The higher score wins.
pub(super) fn score(reach: Reach, power: PowerPreference, kind: AdapterKind) -> (Reach, u32) {
    let preference = match (power, kind) {
        (PowerPreference::HighPerformance, AdapterKind::DiscreteGpu)
        | (PowerPreference::LowPower, AdapterKind::IntegratedGpu) => 4,
        (_, AdapterKind::DiscreteGpu | AdapterKind::IntegratedGpu) => 3,
        (_, AdapterKind::VirtualGpu) => 2,
        _ => 1,
    };
    (reach, preference)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTEGRATED: DrmNode = DrmNode {
        major: 226,
        minor: 128,
    };
    const DISCRETE: DrmNode = DrmNode {
        major: 226,
        minor: 129,
    };
    const CARD: DrmNode = DrmNode {
        major: 226,
        minor: 1,
    };

    #[test]
    fn either_node_of_a_device_matches() {
        let nodes = Some([Some(CARD), Some(INTEGRATED)]);
        for compositor in [CARD, INTEGRATED] {
            assert_eq!(
                reach(compositor, AdapterKind::IntegratedGpu, nodes),
                Reach::Compositor
            );
        }
        assert_eq!(
            reach(DISCRETE, AdapterKind::IntegratedGpu, nodes),
            Reach::Elsewhere
        );
    }

    #[test]
    fn a_device_without_nodes_is_software_or_unknown() {
        assert_eq!(reach(CARD, AdapterKind::Cpu, None), Reach::Software);
        assert_eq!(reach(CARD, AdapterKind::DiscreteGpu, None), Reach::Unknown);
    }

    #[test]
    fn strict_selection_refuses_other_gpus_and_software() {
        assert!(Reach::Elsewhere < Reach::Unknown);
        assert!(Reach::Software < Reach::Unknown);
    }

    #[test]
    fn the_compositors_gpu_beats_the_power_preference() {
        let high = PowerPreference::HighPerformance;
        let shown = score(Reach::Compositor, high, AdapterKind::IntegratedGpu);
        let other = score(Reach::Elsewhere, high, AdapterKind::DiscreteGpu);
        assert!(shown > other);
    }

    #[test]
    fn power_chooses_between_equals() {
        for (power, winner, loser) in [
            (
                PowerPreference::HighPerformance,
                AdapterKind::DiscreteGpu,
                AdapterKind::IntegratedGpu,
            ),
            (
                PowerPreference::LowPower,
                AdapterKind::IntegratedGpu,
                AdapterKind::DiscreteGpu,
            ),
        ] {
            assert!(
                score(Reach::Compositor, power, winner) > score(Reach::Compositor, power, loser)
            );
        }
    }
}
