//! Observe future layouts without constructing or polling their bodies.
use khor_node::Node;
use std::path::Path;
fn future_size<A, F>(_: impl FnOnce(A) -> F) -> usize {
    std::mem::size_of::<F>()
}
#[test]
fn public_serve_and_doctor_future_layouts_are_measured_without_starting_an_owner() {
    eprintln!(
        "DOCTOR_FUTURE_FRAMES {}",
        serde_json::json!({
            "serveFutureBytes":future_size::<Node,_>(Node::serve),
            "coreDoctorFutureBytes":future_size::<&'static Path,_>(|root| khor_gui_core::doctor(root)),
            "nodeDoctorFutureBytes":future_size::<&'static Node,_>(|node| khor_node::doctor::doctor(node)),
            "constructedOrPolledBodies":false,
            "runtimeOrEnvironmentOverrides":false,
            "scope":"Type layouts only; actual served-account default-stack control runs separately."
        })
    );
}
