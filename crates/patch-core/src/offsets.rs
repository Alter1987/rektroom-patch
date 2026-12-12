//! Field offsets in the supported client's objects (byte displacements, not RVAs). Equal numbers in
//! different groups describe different objects.

pub mod local_testing {
    // PlayerPresence fields, also inherited by HeartbeatResponseDTO.
    pub const PLAYER_ID: usize = 0x10;
    pub const PRESENCE_ROOM_INSTANCE: usize = 0x28;
    pub const IS_ONLINE: usize = 0x44;
    // RoomInstance fields; all three identifiers are signed Int64.
    pub const INSTANCE_ID: usize = 0x10;
    pub const ROOM_ID: usize = 0x18;
    pub const SUB_ROOM_ID: usize = 0x20;
}

pub mod account_model {
    pub const RELATIONSHIP: usize = 0x120;
    pub const ID: usize = 0x290;
}

pub mod relationship {
    pub const TYPE: usize = 0x14;
}

pub mod friend_import {
    pub const SELECTED_ACCOUNTS: usize = 0xD8;
    pub const STATIC_FIELDS: usize = 0x20;
}

pub mod int_list {
    pub const ITEMS: usize = 0x10;
    pub const COUNT: usize = 0x18;
}

pub mod managed_array {
    pub const LENGTH: usize = 0x18;
    pub const DATA: usize = 0x20;
}

pub mod delegate {
    pub const METHOD_POINTER: usize = 0x10;
    pub const INVOKE_IMPLEMENTATION: usize = 0x18;
}

pub mod method_info {
    pub const BODY: usize = 0x58;
    pub const PARAMETER_COUNT: usize = 0x21;
}

pub mod screen_share {
    pub const PRIMARY_PRESET: usize = 0x80;
    pub const SECONDARY_PRESET: usize = 0x88;
}

pub mod screen_share_preset {
    pub const FRAMES_PER_SECOND: usize = 0x10;
}

pub mod circuit_registry {
    pub const DECLARATIONS: usize = 0x78;
}

pub mod roomie_manager {
    pub const CONVERSATION_ACCESS: usize = 0x4A;
    pub const COMPANION_ACCESS: usize = 0x4C;
}

pub mod roomie_tool {
    pub const CONTROLLER: usize = 0x80;
}

pub mod roomie_controller {
    pub const MANAGER: usize = 0x70;
}

pub mod byte_array {
    pub const LENGTH: usize = 0x18;
    pub const DATA: usize = 0x20;
}

pub mod tachyon {
    pub const RSA_PROVIDER: usize = 0x48;
}

pub mod rsa_class {
    pub const IMPORT_XML: usize = 0x208;
    pub const IMPORT_XML_METHOD: usize = 0x210;
}

pub mod string {
    pub const LENGTH: usize = 0x10;
    pub const CHARACTERS: usize = 0x14;
}

pub mod http_request {
    pub const URI: usize = 0x10;
    pub const RESPONSE: usize = 0x70;
}

pub mod tls_authentication {
    pub const TARGET_URI: usize = 0x20;
}

pub mod http_response {
    pub const STATUS_CODE: usize = 0x18;
}

pub mod spawner_previews {
    pub const ASYNC_STATE: usize = 0;
    pub const LOAD_OWNER: usize = 0x20;
    pub const INNER_TASK: usize = 0x30;
    pub const TASK_FLAGS: usize = 0x38;
    pub const GRAPH_BINDING: usize = 0xE0;
    pub const PREVIEW_ENABLED: usize = 0x108;
    pub const PREVIEW_IN_PROGRESS: usize = 0x118;
    pub const SERIALIZED_TEMPLATE: usize = 0x148;
}
