//! What the protocols written here share: less ceremony, and Hyprland's own protocols.

use smithay::reexports::wayland_server::Client;

use crate::state::ClientState;

/// What a protocol keeps for a global that only trusted programs see.
pub(crate) struct Trusted;

/// Whether a program may see and steer others. One in a sandbox that says so may not.
pub(crate) fn is_trusted(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_none_or(|state| state.security.is_none())
}

/// Offers a protocol to programs that aren't in a sandbox. The function runs when one asks for it.
#[macro_export]
macro_rules! offer_trusted {
    ($manager:ty, $bound:expr) => {
        impl smithay::reexports::wayland_server::GlobalDispatch<$manager, $crate::wayland::Trusted>
            for $crate::state::State
        {
            fn bind(
                state: &mut Self,
                _: &smithay::reexports::wayland_server::DisplayHandle,
                client: &smithay::reexports::wayland_server::Client,
                new: smithay::reexports::wayland_server::New<$manager>,
                _: &$crate::wayland::Trusted,
                init: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
            ) {
                let manager = init.init(new, ());
                let bound: fn(
                    &mut $crate::state::State,
                    &smithay::reexports::wayland_server::Client,
                    $manager,
                ) = $bound;
                bound(state, client, manager);
            }

            fn can_view(
                client: smithay::reexports::wayland_server::Client,
                _: &$crate::wayland::Trusted,
            ) -> bool {
                $crate::wayland::is_trusted(&client)
            }
        }
    };
}

/// Answers the requests to an object with a function, and its end with another one.
#[macro_export]
macro_rules! answer {
    ($object:ty, $data:ty, $request:expr) => {
        $crate::answer!($object, $data, $request, |_, _, _| {});
    };
    ($object:ty, $data:ty, $request:expr, $gone:expr) => {
        impl smithay::reexports::wayland_server::Dispatch<$object, $data> for $crate::state::State {
            fn request(
                state: &mut Self,
                _: &smithay::reexports::wayland_server::Client,
                object: &$object,
                request: <$object as smithay::reexports::wayland_server::Resource>::Request,
                data: &$data,
                _: &smithay::reexports::wayland_server::DisplayHandle,
                init: &mut smithay::reexports::wayland_server::DataInit<'_, Self>,
            ) {
                let answer: fn(
                    &mut $crate::state::State,
                    &$object,
                    <$object as smithay::reexports::wayland_server::Resource>::Request,
                    &$data,
                    &mut smithay::reexports::wayland_server::DataInit<'_, $crate::state::State>,
                ) = $request;
                answer(state, object, request, data, init);
            }

            fn destroyed(
                state: &mut Self,
                _: smithay::reexports::wayland_server::backend::ClientId,
                object: &$object,
                data: &$data,
            ) {
                let gone: fn(&mut $crate::state::State, &$object, &$data) = $gone;
                gone(state, object, data);
            }
        }
    };
}

/// Code made from the files in `protocols/`, which are Hyprland's.
macro_rules! generated {
    ($name:ident, $file:literal, [$($($more:ident)::+),*]) => {
        #[allow(
            unused_imports,
            unreachable_pub,
            dead_code,
            clippy::all,
            reason = "it is made by wayland-scanner, and each file needs others of these"
        )]
        pub(crate) mod $name {
            use smithay::reexports::wayland_server;
            use smithay::reexports::wayland_server::protocol::*;
            $(use $($more)::+::*;)*

            pub mod __interfaces {
                use smithay::reexports::wayland_server;
                use smithay::reexports::wayland_server::backend as wayland_backend;
                use smithay::reexports::wayland_server::protocol::__interfaces::*;
                $(use $($more)::+::__interfaces::*;)*
                wayland_scanner::generate_interfaces!($file);
            }
            use self::__interfaces::*;
            wayland_scanner::generate_server_code!($file);
        }
    };
}

generated!(ctm, "protocols/hyprland-ctm-control-v1.xml", []);
generated!(focus_grab, "protocols/hyprland-focus-grab-v1.xml", []);
generated!(shortcuts, "protocols/hyprland-global-shortcuts-v1.xml", []);
generated!(lock_notify, "protocols/hyprland-lock-notify-v1.xml", []);
generated!(surface, "protocols/hyprland-surface-v1.xml", []);
generated!(
    export,
    "protocols/hyprland-toplevel-export-v1.xml",
    [smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server]
);
generated!(
    workspace_source,
    "protocols/hyprland-workspace-image-capture-source-v1.xml",
    [
        smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server,
        smithay::reexports::wayland_protocols::ext::workspace::v1::server
    ]
);
generated!(
    mapping,
    "protocols/hyprland-toplevel-mapping-v1.xml",
    [
        smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server,
        smithay::reexports::wayland_protocols::ext::foreign_toplevel_list::v1::server
    ]
);
