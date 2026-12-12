//! Addresses (RVAs) in the supported client, measured on build 20260323.14 only. Unity and Referee
//! groups are relative to those modules; every other group is relative to GameAssembly.dll.

pub mod unity {
    // ApiTable holds runtime function pointers, not executable method bodies.
    // CallGateArena is the measured zero-filled executable region used by Gate.
    pub const API_TABLE: usize = 0x1E9D890;
    pub const CALL_GATE_ARENA: usize = 0x1981840;
}

pub mod game_assembly {
    pub const IMAGE_SIZE: usize = 0x1158F000;
}

pub mod il2cpp {
    pub const WRITE_BARRIER: usize = 0xC3F3E0;
    pub const BYTE_ARRAY_NEW: usize = 0xC3F460;
    pub const RESOLVE_TYPE: usize = 0xC400D0;
    pub const INITIALIZE_CLASS: usize = 0xC40430;
}

pub mod metadata {
    // These are pointer slots resolved by IL2CPP, not functions to call. Resolve
    // them on the appropriate managed task before class initialization/allocation.
    pub const RELATIONSHIPS_TYPE_SLOT: usize = 0xFC81278;
    pub const BYTE_ARRAY_TYPE_SLOT: usize = 0xFCCC8F0;
    pub const FRIEND_IMPORT_TYPE_SLOT: usize = 0xFCF4A50;
    pub const PROMISE_ARRAY_TYPE_SLOT: usize = 0xFD14970;
    pub const ALL_PROMISE_TYPE_SLOT: usize = 0xFCE6A38;
    pub const IMPORT_ACTION_TYPE_SLOT: usize = 0xFDDA050;
    pub const IMPORT_ACTION_METHOD_SLOT: usize = 0xFC1F310;
    pub const IMPORT_ERROR_ACTION_TYPE_SLOT: usize = 0xFCAEAF8;
    pub const IMPORT_ERROR_METHOD_SLOT: usize = 0xFC1EFC0;
}

pub mod uri {
    pub const TO_STRING: usize = 0xAC4D810;
    pub const CONSTRUCTOR: usize = 0xAC4EAC0;
}

pub mod local_testing {
    // RecNet static methods: VPLUWCANMZA(), GUDYYSHFFKE(Int32),
    // WMGYGEVJQHF(HeartbeatResponseDTO), each with hidden MethodInfo.
    pub const LOCAL_ACCOUNT_ID: usize = 0x9423480;
    pub const PLAYER_PRESENCE: usize = 0x94F74E0;
    pub const APPLY_HEARTBEAT: usize = 0x9500040;
}

pub mod friends {
    pub const SEND_REQUEST: usize = 0x953F250;
    pub const REQUEST_WRAPPER: usize = 0x2065C70;
    pub const TOGGLE_RELATIONSHIP: usize = 0x2456CC0;
    pub const SEND_GESTURE_REQUEST: usize = 0x1E2E3C0;
    pub const PARTY_GESTURE: usize = 0x1E30980;
    pub const RECEIVE_GESTURE_REQUEST: usize = 0x1E2DD90;
    pub const OWNED_LOCALLY: usize = 0x9AC8750;
    pub const OBJECT_EXISTS: usize = 0xB415990;
    pub const HAND_TRANSFORM: usize = 0x1CC6C20;
    pub const TRANSFORM_POSITION: usize = 0xB43BEC0;
    pub const NETWORK_PLAYER: usize = 0x19FEC20;
    pub const IMPORT_SELECTED: usize = 0x26EAE90;
    pub const IMPORT_CLEANUP: usize = 0x26EC320;
    pub const IMPORT_ERROR: usize = 0x26EC1D0;
    pub const IMPORT_IS_SELECTED: usize = 0x26EB5B0;
    pub const IMPORT_TOGGLE_SELECTED: usize = 0x26EBCB0;
    pub const IMPORT_EVENT_INVOKE: usize = 0x54E7FA0;
    pub const ACTION_CONSTRUCTOR: usize = 0x148B9E0;
    pub const ERROR_ACTION_CONSTRUCTOR: usize = 0x10E7D50;
    pub const ALL_PROMISE_CONSTRUCTOR: usize = 0x9DA2470;
    pub const PROMISE_THEN: usize = 0x9DA3190;
    pub const PROMISE_ERROR: usize = 0x9DA3020;
}

pub mod desktop_capture {
    pub const BOUNDS: usize = 0x1A034E0;
    pub const CAPTURE: usize = 0x1A03670;
    pub const RECEIVE_FRAME: usize = 0x16CA010; // NUCNWALGMIP(Byte[]); diagnostic only.
    pub const SEND_CHUNK: usize = 0x16C97B0; // JDHGUYZICKL(); native packet dispatch.
    pub const SERIALIZE_ARRAY: usize = 0x9AD4260; // RYVCIIOUZLU.DIJQDPKNCFT.
    // BC8640 is the boxed adjustor thunk; use the measured unboxed three-register body.
    pub const WRITER_RESERVE: usize = 0x3D55BC0;
    pub const UPDATE: usize = 0x16CAFE0;
}

pub mod test_cases {
    pub const CLEAR_CASES_AND_RUNS: usize = 0x9569FE0;
    pub const INVALIDATE_PLANS: usize = 0x956AA00;
}

pub mod http {
    pub const SEND_REQUEST: usize = 0x8FA14B0;
    pub const NOTIFY_SERVER_CERTIFICATE: usize = 0x8FA51E0;
    pub const CALL_CALLBACK: usize = 0x8FAADC0;
}

pub mod images {
    pub const VERIFY: usize = 0x949C580;
}

pub mod netcode {
    pub const SET_OFFLINE: usize = 0x9A95950;
}

pub mod tachyon {
    pub const CONSTRUCTOR: usize = 0x9AA3DD0;
    pub const CONNECTED: usize = 0x9AA2CE0;
    pub const DISCONNECTED: usize = 0x9AA3390;
    pub const FAILURE: usize = 0x9AA3470;
}

pub mod session {
    pub const FATAL_QUIT: usize = 0x2056EE0;
    pub const MODULE_SCAN_DETECTED: usize = 0x203C270;
    // CheatManager.CheckForDUIDMismatch(out string mismatchedDUID, out string
    // actualDUID) -> bool, an instance method on this build (2025 had one out).
    // The entry is prologue-stolen like HTTP::SendRequest: the live image reads
    // `nop; jmp <thunk outside the module>` and the on-disk bytes are filler.
    pub const CHECK_FOR_DUID_MISMATCH: usize = 0x202CC40;
}

pub mod circuits {
    pub const NEW_PLAYER_PROPERTY_TYPE_READ: usize = 0x2E8733F;
    pub const REMOVE_FUNCTION: usize = 0x114FEB0;
}

pub mod roomie {
    pub const IS_IN_NO_CREDIT_MODE: usize = 0x14C9290;
    pub const HAS_NO_ENERGY: usize = 0x2778370;
    pub const WHEEL_ACCESS: usize = 0x127D460;
    // Return site, not hook target: restrict the shared getter override to the
    // equipment wheel. The callback must remain noinline for _ReturnAddress.
    pub const WHEEL_ACCESS_RETURN: usize = 0x1F99718;
}

pub mod referee {
    // Injector bootstrap slot/instruction and diagnostic fault sites. Use the
    // Referee base, never the GameAssembly base or another client's address table.
    pub const ARENA_SLOT: usize = 0x6C10858;
    pub const BOOTSTRAP_INSTRUCTION: usize = 0x69839D;
    pub const OBSERVED_FAULT1: usize = 0x62BB0B;
    pub const OBSERVED_FAULT2: usize = 0x216D035;
}

pub mod spawner_previews {
    pub const LOAD_MOVE_NEXT: usize = 0xA1D1120;
    pub const MASTER_UPDATE_PREVIEW: usize = 0x1D82220;
    pub const UPDATE: usize = 0x1D861B0;
    pub const DISABLE: usize = 0x1D83790;
    pub const DESTROY: usize = 0x1D82F80;
}
