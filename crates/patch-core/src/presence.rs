//! Local testing (Maker Room, Maker Room 2, Studio): the server's heartbeat says the player is in a
//! server room, which would cancel the local load. The patch clears that room from the heartbeat
//! while the player is in a local test instance.

use crate::offsets::local_testing as o;
use std::ffi::c_void;

/// Instance ids of the local test modes.
pub const LOCAL_TEST_INSTANCES: [i64; 3] = [-3, -4, -5];

/// Clears the server room in `response` (a heartbeat) when it's this player's, online, and the
/// local `presence` is in a local test instance of a real room. Returns that instance id, or 0
/// when nothing changed. `write_barrier` is IL2CPP's barrier for the cleared reference.
///
/// # Safety
/// `response` and `presence` must be null or point at the client's objects of those types.
pub unsafe fn project(response: *mut u8, presence: *mut u8, player_id: i32, write_barrier: impl Fn(*mut *mut c_void, *mut c_void)) -> i64 {
    if response.is_null() || presence.is_null() || player_id <= 0 {
        return 0;
    }
    if *(response.add(o::PLAYER_ID) as *const i32) != player_id || *response.add(o::IS_ONLINE) == 0 {
        return 0;
    }
    let local = *(presence.add(o::PRESENCE_ROOM_INSTANCE) as *const *mut u8);
    let server = response.add(o::PRESENCE_ROOM_INSTANCE) as *mut *mut c_void;
    if local.is_null() || (*server).is_null() {
        return 0;
    }
    let id = *(local.add(o::INSTANCE_ID) as *const i64);
    if !LOCAL_TEST_INSTANCES.contains(&id) || *(local.add(o::ROOM_ID) as *const i64) <= 0 || *(local.add(o::SUB_ROOM_ID) as *const i64) <= 0 {
        return 0;
    }
    *server = std::ptr::null_mut();
    write_barrier(server, std::ptr::null_mut());
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Byte buffers aligned like the client's objects.
    #[repr(C, align(8))]
    #[derive(Clone, Copy)]
    struct Obj([u8; 0x48]);

    #[test]
    fn clears_the_server_room_only_for_local_tests() {
        let mut instance_obj = Obj([0; 0x48]);
        let instance = &mut instance_obj.0;
        let set = |buf: &mut [u8], at: usize, v: i64| buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
        set(instance, o::INSTANCE_ID, -4);
        set(instance, o::ROOM_ID, 7);
        set(instance, o::SUB_ROOM_ID, 8);
        let mut presence_obj = Obj([0; 0x48]);
        let presence = &mut presence_obj.0;
        presence[o::PRESENCE_ROOM_INSTANCE..o::PRESENCE_ROOM_INSTANCE + 8].copy_from_slice(&(instance.as_mut_ptr() as usize).to_le_bytes());
        let server_room = 0x1234usize;
        let make_response = |player: i32, online: u8| {
            let mut obj = Obj([0; 0x48]);
            let r = &mut obj.0;
            r[o::PLAYER_ID..o::PLAYER_ID + 4].copy_from_slice(&player.to_le_bytes());
            r[o::IS_ONLINE] = online;
            r[o::PRESENCE_ROOM_INSTANCE..o::PRESENCE_ROOM_INSTANCE + 8].copy_from_slice(&server_room.to_le_bytes());
            obj
        };
        let barriers = Cell::new(0);
        let barrier = |_: *mut *mut c_void, v: *mut c_void| {
            assert!(v.is_null());
            barriers.set(barriers.get() + 1)
        };
        let mut other = make_response(6, 1);
        let mut offline = make_response(5, 0);
        unsafe {
            assert_eq!(project(other.0.as_mut_ptr(), presence.as_mut_ptr(), 5, barrier), 0);
            assert_eq!(project(offline.0.as_mut_ptr(), presence.as_mut_ptr(), 5, barrier), 0);
            let mut mine = make_response(5, 1);
            assert_eq!(project(mine.0.as_mut_ptr(), presence.as_mut_ptr(), 5, barrier), -4);
            assert_eq!(&mine.0[o::PRESENCE_ROOM_INSTANCE..o::PRESENCE_ROOM_INSTANCE + 8], &[0; 8]);
            set(instance, o::INSTANCE_ID, 99);
            let mut online_room = make_response(5, 1);
            assert_eq!(project(online_room.0.as_mut_ptr(), presence.as_mut_ptr(), 5, barrier), 0, "a normal room stays");
        }
        assert_eq!(barriers.get(), 1);
    }
}
