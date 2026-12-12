//! Friend requests, the friend import, the handshake gesture, and the profile toggle. The retired
//! backend's "friend requests are disabled" paths are replaced with the client's own native request
//! flow, which keeps every blocked/pending/already-friend check and updates the relationship cache.

use super::{cstr, read, state, State};
use crate::log::{log, vlog};
use crate::runtime::{self, hook};
use crate::seh::guard;
use crate::{methods as m, offsets as o};
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::Mutex;

/// The selected ids of imports in flight, keyed by the import model pointer.
static PENDING: Mutex<Option<HashMap<usize, Vec<i32>>>> = Mutex::new(None);

fn pending<R>(f: impl FnOnce(&mut HashMap<usize, Vec<i32>>) -> R) -> R {
    let mut guard = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Resolves a metadata type/method slot and returns the pointer it now holds.
unsafe fn metadata(s: &State, offset: usize) -> usize {
    let slot = (runtime::game() + offset) as *mut usize;
    call!(s.resolve_type, unsafe extern "system" fn(*mut usize))(slot);
    slot.read()
}

// ---- profile and single requests ----

unsafe extern "system" fn friend_request(instance: usize, player_id: i32, source: i32, show_feedback: bool, method: usize) -> usize {
    let s = state();
    if instance == 0 || player_id <= 0 {
        return call!(s.friend_request_original, unsafe extern "system" fn(usize, i32, i32, bool, usize) -> usize)(instance, player_id, source, show_feedback, method);
    }
    let mut sent = 0usize;
    let ok = guard(|| {
        let slot = (runtime::game() + m::metadata::RELATIONSHIPS_TYPE_SLOT) as *mut usize;
        call!(s.resolve_type, unsafe extern "system" fn(*mut usize))(slot);
        call!(s.initialize_class, unsafe extern "system" fn(usize))(slot.read());
        vlog!("[Friends] dispatching native friend request source={source}");
        sent = call!(s.send_friend_request, unsafe extern "system" fn(i32, i32, usize) -> usize)(player_id, source, 0);
    });
    if ok {
        return sent;
    }
    log!("[Friends] native request fault; retaining original failure response");
    call!(s.friend_request_original, unsafe extern "system" fn(usize, i32, i32, bool, usize) -> usize)(instance, player_id, source, show_feedback, method)
}

unsafe extern "system" fn toggle_relationship(instance: usize, method: usize) {
    let s = state();
    let mut handled = false;
    guard(|| {
        if instance == 0 {
            return;
        }
        let relationship = read::<usize>(instance, o::account_model::RELATIONSHIP);
        let id = read::<i32>(instance, o::account_model::ID);
        // Only the None/null branch is replaced; pending, outgoing and friend states stay native.
        if id > 0 && (relationship == 0 || read::<i32>(relationship, o::relationship::TYPE) == 0) {
            let slot = (runtime::game() + m::metadata::RELATIONSHIPS_TYPE_SLOT) as *mut usize;
            call!(s.resolve_type, unsafe extern "system" fn(*mut usize))(slot);
            call!(s.initialize_class, unsafe extern "system" fn(usize))(slot.read());
            vlog!("[Friends] profile dispatching native friend request");
            call!(s.send_friend_request, unsafe extern "system" fn(i32, i32, usize) -> usize)(id, 0, 0);
            handled = true;
        }
    });
    if !handled {
        call!(s.toggle_relationship_original, unsafe extern "system" fn(usize, usize))(instance, method);
    }
}

// ---- handshake gesture ----

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

unsafe extern "system" fn gesture_friend_request(instance: usize, player: usize, position: usize, offerer: bool, method: usize) {
    let s = state();
    if instance != 0 && player != 0 && position != 0 {
        let ok = guard(|| {
            vlog!("[Friends] handshake entering native restriction/gesture flow offerer={offerer}");
            call!(s.receive_gesture, unsafe extern "system" fn(usize, usize, usize, bool))(instance, player, position, offerer);
        });
        if ok {
            return;
        }
        log!("[Friends] handshake flow fault; retaining original failure response");
    }
    call!(s.gesture_friend_original, unsafe extern "system" fn(usize, usize, usize, bool, usize))(instance, player, position, offerer, method);
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn party_gesture(instance: usize, first_hand: usize, second_hand: usize, gesture: i32, first_player: usize, second_player: usize, offerer: bool, method: usize) {
    let s = state();
    // Gesture 4 (handshake) inlines the request flow, so the single hook never sees it; mirror the
    // branch's checks and midpoint. Every other gesture keeps its original path.
    if gesture == 4 && instance != 0 && first_hand != 0 && second_hand != 0 && second_player != 0 {
        let mut handled = false;
        let ok = guard(|| {
            vlog!("[Friends] detected handshake gesture offerer={offerer}");
            if !call!(s.gesture_owned_locally, unsafe extern "system" fn(usize, usize) -> bool)(instance, 0) {
                handled = true;
                return;
            }
            if !call!(s.gesture_object_exists, unsafe extern "system" fn(usize, usize, usize) -> bool)(second_hand, 0, 0) {
                handled = true;
                return;
            }
            let first_transform = call!(s.gesture_hand_transform, unsafe extern "system" fn(usize, usize) -> usize)(first_hand, 0);
            let second_transform = call!(s.gesture_hand_transform, unsafe extern "system" fn(usize, usize) -> usize)(second_hand, 0);
            let player = call!(s.gesture_network_player, unsafe extern "system" fn(usize, usize) -> usize)(second_player, 0);
            if first_transform != 0 && second_transform != 0 && player != 0 {
                let (mut first, mut second) = (Vec3::default(), Vec3::default());
                let f = call!(s.gesture_transform_position, unsafe extern "system" fn(*mut Vec3, usize, usize) -> *mut Vec3);
                f(&mut first, first_transform, 0);
                f(&mut second, second_transform, 0);
                let mid = Vec3 { x: first.x + (second.x - first.x) * 0.5, y: first.y + (second.y - first.y) * 0.5, z: first.z + (second.z - first.z) * 0.5 };
                vlog!("[Friends] detected handshake entering native restriction/gesture flow");
                call!(s.receive_gesture, unsafe extern "system" fn(usize, usize, *const Vec3, bool))(instance, player, &mid, offerer);
                handled = true;
            }
        });
        if ok && handled {
            return;
        }
        if !ok {
            log!("[Friends] detected handshake fault; retaining original gesture response");
        }
    }
    call!(s.party_gesture_original, unsafe extern "system" fn(usize, usize, usize, i32, usize, usize, bool, usize))(instance, first_hand, second_hand, gesture, first_player, second_player, offerer, method);
}

// ---- friend import ----

/// Builds a delegate whose two code pointers are replaced with our `callback`, keeping the native
/// Action target and metadata. Returns 0 on any mismatch.
unsafe fn import_callback(s: &State, model: usize, failure: bool) -> usize {
    let (type_slot, method_slot, body, params) = if failure {
        (m::metadata::IMPORT_ERROR_ACTION_TYPE_SLOT, m::metadata::IMPORT_ERROR_METHOD_SLOT, m::friends::IMPORT_ERROR, 1u8)
    } else {
        (m::metadata::IMPORT_ACTION_TYPE_SLOT, m::metadata::IMPORT_ACTION_METHOD_SLOT, m::friends::IMPORT_CLEANUP, 0u8)
    };
    let klass = metadata(s, type_slot);
    let method = metadata(s, method_slot);
    if method == 0
        || read::<usize>(method, o::method_info::BODY) != runtime::game() + body
        || read::<u8>(method, o::method_info::PARAMETER_COUNT) != params
    {
        log!("[Friends] import callback signature unavailable");
        return 0;
    }
    let action = call!(s.object_new, unsafe extern "system" fn(usize) -> usize)(klass);
    if action == 0 {
        return 0;
    }
    if failure {
        call!(s.import_error_action_ctor, unsafe extern "system" fn(usize, usize, usize, usize))(action, model, method, 0);
    } else {
        call!(s.import_action_ctor, unsafe extern "system" fn(usize, usize, usize, usize))(action, model, method, 0);
    }
    let callback = if failure { import_failed as unsafe extern "system" fn(usize, usize, usize) as usize } else { import_succeeded as unsafe extern "system" fn(usize, usize) as usize };
    super::write_at::<usize>(action, o::delegate::METHOD_POINTER, callback);
    super::write_at::<usize>(action, o::delegate::INVOKE_IMPLEMENTATION, callback);
    action
}

unsafe fn import_succeeded_work(s: &State, model: usize) {
    let ids = match pending(|p| p.remove(&model)) {
        Some(ids) => ids,
        None => return,
    };
    // Drop only the dispatched selections, keeping any newly selected accounts.
    for &id in &ids {
        if call!(s.import_is_selected, unsafe extern "system" fn(usize, i32, usize) -> bool)(model, id, 0) {
            call!(s.import_toggle_selected, unsafe extern "system" fn(usize, i32, usize))(model, id, 0);
        }
    }
    call!(s.import_cleanup, unsafe extern "system" fn(usize, usize))(model, 0);
    let klass = metadata(s, m::metadata::FRIEND_IMPORT_TYPE_SLOT);
    call!(s.initialize_class, unsafe extern "system" fn(usize))(klass);
    let fields = read::<usize>(klass, o::friend_import::STATIC_FIELDS);
    let event = (fields as *const usize).read();
    // Find the inflated OnFriendsImported Invoke by its body address.
    let mut iterator = 0usize;
    let mut invoke = 0usize;
    loop {
        let candidate = call!(s.class_methods, unsafe extern "system" fn(usize, *mut usize) -> usize)(call!(s.object_class, unsafe extern "system" fn(usize) -> usize)(event), &mut iterator);
        if candidate == 0 {
            break;
        }
        let name = call!(s.method_name, unsafe extern "system" fn(usize) -> *const i8)(candidate);
        if !name.is_null() && CStr::from_ptr(name).to_bytes() == b"Invoke" && read::<usize>(candidate, o::method_info::BODY) == runtime::game() + m::friends::IMPORT_EVENT_INVOKE {
            invoke = candidate;
            break;
        }
    }
    if invoke == 0 {
        log!("[Friends] import completed but completion event method unavailable");
        return;
    }
    log!("[Friends] import requests completed count={}", ids.len());
    call!(s.import_event_invoke, unsafe extern "system" fn(usize, i32, usize))(event, ids.len() as i32, invoke);
}

unsafe extern "system" fn import_succeeded(model: usize, _unused: usize) {
    let s = state();
    if !guard(|| import_succeeded_work(s, model)) {
        log!("[Friends] import completion fault");
    }
}

unsafe fn import_failed_work(s: &State, model: usize, error: usize) {
    pending(|p| p.remove(&model));
    log!("[Friends] import request failed; retaining native error feedback");
    call!(s.import_error, unsafe extern "system" fn(usize, usize, usize))(model, error, 0);
    call!(s.import_cleanup, unsafe extern "system" fn(usize, usize))(model, 0);
}

unsafe extern "system" fn import_failed(model: usize, error: usize, _unused: usize) {
    let s = state();
    if !guard(|| import_failed_work(s, model, error)) {
        log!("[Friends] import error feedback fault");
    }
}

/// Dispatches the model's selected ids as ordinary friend requests. Returns whether this hook
/// handled the action (so the original dialog is skipped). `dispatched` records whether requests
/// actually went out, for the fault path.
unsafe fn import_selected_work(s: &State, model: usize, dispatched: &mut bool) -> bool {
    let selected = read::<usize>(model, o::friend_import::SELECTED_ACCOUNTS);
    if selected == 0 {
        return false;
    }
    let items = read::<usize>(selected, o::int_list::ITEMS);
    let count = read::<i32>(selected, o::int_list::COUNT);
    if items == 0 || count <= 0 || count as usize > read::<usize>(items, o::managed_array::LENGTH) {
        return false;
    }
    let first = (items + o::managed_array::DATA) as *const i32;
    let ids: Vec<i32> = (0..count as usize).map(|i| first.add(i).read()).collect();
    if ids.iter().any(|&id| id <= 0) {
        return false;
    }
    let success = import_callback(s, model, false);
    let failure = import_callback(s, model, true);
    let array_type = metadata(s, m::metadata::PROMISE_ARRAY_TYPE_SLOT);
    let all_type = metadata(s, m::metadata::ALL_PROMISE_TYPE_SLOT);
    let promises = call!(s.byte_array_new, unsafe extern "system" fn(usize, usize) -> usize)(array_type, ids.len());
    let all = call!(s.object_new, unsafe extern "system" fn(usize) -> usize)(all_type);
    if success == 0 || failure == 0 || promises == 0 || all == 0 {
        return false;
    }
    let relationships = metadata(s, m::metadata::RELATIONSHIPS_TYPE_SLOT);
    call!(s.initialize_class, unsafe extern "system" fn(usize))(relationships);
    if !pending(|p| p.insert(model, ids.clone()).is_none()) {
        vlog!("[Friends] import already pending");
        return true;
    }
    *dispatched = true;
    log!("[Friends] import dispatching selected requests count={}", ids.len());
    for (i, &id) in ids.iter().enumerate() {
        // Source 1 = FailedPlatformFriendImport: ordinary requests, each needing acceptance.
        let request = call!(s.send_friend_request, unsafe extern "system" fn(i32, i32, usize) -> usize)(id, 1, 0);
        if request == 0 {
            import_failed_work(s, model, call!(s.string_new, unsafe extern "system" fn(*const u8) -> usize)(cstr("Unable to send imported friend requests.").as_ptr()));
            return true;
        }
        let field = (promises + o::managed_array::DATA + i * std::mem::size_of::<usize>()) as *mut usize;
        field.write(request);
        call!(s.write_barrier, unsafe extern "system" fn(*mut c_void, *mut c_void))(field as *mut c_void, request as *mut c_void);
    }
    call!(s.all_promise_ctor, unsafe extern "system" fn(usize, usize, usize))(all, promises, 0);
    call!(s.promise_error, unsafe extern "system" fn(usize, usize, usize) -> usize)(all, failure, 0);
    call!(s.promise_then, unsafe extern "system" fn(usize, usize, usize) -> usize)(all, success, 0);
    true
}

unsafe extern "system" fn import_selected_friends(model: usize, method: usize) {
    let s = state();
    let mut dispatched = false;
    let mut done = false;
    let ok = guard(|| {
        if model != 0 {
            done = import_selected_work(s, model, &mut dispatched);
        }
    });
    if ok && done {
        return;
    }
    if !ok {
        log!("[Friends] import action fault dispatched={dispatched}");
        if dispatched {
            import_failed(model, call!(s.string_new, unsafe extern "system" fn(*const u8) -> usize)(cstr("Unable to complete imported friend requests.").as_ptr()), 0);
            return;
        }
    }
    call!(s.import_selected_original, unsafe extern "system" fn(usize, usize))(model, method);
}

/// Creates and queues the friend hooks. All gates were resolved in `initialize`.
pub(crate) fn install(st: &mut State) -> bool {
    let ptr = |p: &usize| p as *const usize as *mut *mut c_void;
    unsafe {
        hook(m::friends::IMPORT_SELECTED, import_selected_friends as *mut c_void, ptr(&st.import_selected_original), "FriendImport.NativeSelectedRequests")
            && hook(m::friends::REQUEST_WRAPPER, friend_request as *mut c_void, ptr(&st.friend_request_original), "Relationships.NativeFriendRequests")
            && hook(m::friends::TOGGLE_RELATIONSHIP, toggle_relationship as *mut c_void, ptr(&st.toggle_relationship_original), "AccountModel.NativeFriendRequests")
            && hook(m::friends::SEND_GESTURE_REQUEST, gesture_friend_request as *mut c_void, ptr(&st.gesture_friend_original), "PlayerParty.NativeHandshakeFriends")
            && hook(m::friends::PARTY_GESTURE, party_gesture as *mut c_void, ptr(&st.party_gesture_original), "PlayerParty.DetectedHandshakeFriends")
    }
}
