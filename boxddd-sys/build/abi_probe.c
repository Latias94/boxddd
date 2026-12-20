#include <stddef.h>
#include <stdint.h>

#include "box3d/box3d.h"
#include "broad_phase.h"
#include "body.h"
#include "contact.h"
#include "dynamic_tree.h"
#include "island.h"
#include "physics_world.h"
#include "recording.h"
#include "shape.h"
#include "table.h"
#include "boxddd_private_layouts.h"

// Mesh instances bound the per-child array stride. Materials and shared
// geometry blobs are separate sections in b3CreateCompound.
_Static_assert(sizeof(b3MeshInstance) >= sizeof(b3HullInstance) &&
               sizeof(b3MeshInstance) >= sizeof(b3CompoundCapsule) &&
               sizeof(b3MeshInstance) >= sizeof(b3CompoundSphere), "unexpected compound stride");
_Static_assert(B3_MAX_SHAPES == (1 << 22), "unexpected B3_MAX_SHAPES");

// Pin the limits in the vendored constants.h and both sets of Rust bindings.
_Static_assert(B3_MAX_MANIFOLD_POINTS == 4, "B3_MAX_MANIFOLD_POINTS must match Rust bindings");
_Static_assert(B3_MAX_MANIFOLDS == 8, "B3_MAX_MANIFOLDS must match Rust bindings");
_Static_assert(B3_MAX_WORKERS == 32, "B3_MAX_WORKERS must match Rust bindings");
_Static_assert(B3_MAX_WORLDS == 128, "B3_MAX_WORLDS must match Rust bindings");
_Static_assert(B3_TREE_STACK_SIZE == 512, "unexpected B3_TREE_STACK_SIZE");
_Static_assert(sizeof(b3Pos) == 3 * (BOXDDD_EXPECT_DOUBLE ? sizeof(double) : sizeof(float)),
               "b3Pos must match the double-precision feature");
_Static_assert((B3_ENABLE_VALIDATION != 0) == BOXDDD_EXPECT_VALIDATION,
               "B3_ENABLE_VALIDATION must match the validate feature");
_Static_assert(B3_DEBUG == BOXDDD_EXPECT_DEBUG, "NDEBUG must match the build configuration");

_Static_assert(sizeof(b3RecHeader) == 48, "unexpected recording header size");
_Static_assert(offsetof(b3RecHeader, lengthScale) == 12, "unexpected lengthScale offset");
_Static_assert(offsetof(b3RecHeader, snapshotSize) == 24, "unexpected snapshotSize offset");
_Static_assert(offsetof(b3RecHeader, registryOffset) == 32, "unexpected registryOffset offset");
_Static_assert(offsetof(b3RecHeader, registryByteCount) == 40, "unexpected registryByteCount offset");
_Static_assert(B3_REC_MAGIC == 0x43523342u, "unexpected recording magic");
_Static_assert(B3_REC_VERSION_MAJOR == 9, "unexpected recording version");
// recording.h generates these enum values from recording_ops.inl.
_Static_assert(b3_recOpStep == 0x80, "unexpected Step opcode");
_Static_assert(b3_recOpDestroyWorld == 0x01, "unexpected DestroyWorld opcode");
_Static_assert(sizeof(b3WorldId) == 4, "unexpected recorded world id size");

// Keep in field order with NativeAbi in src/lib.rs.
typedef struct BoxdddNativeAbi {
    size_t body_size;
    size_t body_sim_size;
    size_t body_state_size;
    size_t shape_size;
    size_t aabb_size;
    size_t contact_size;
    size_t island_size;
    size_t tree_node_size;
    size_t set_item_size;
    size_t height_field_header_size;
    size_t mesh_header_size;
    size_t mesh_node_size;
    size_t qh_vertex_size;
    size_t compound_header_size;
    size_t compound_child_size;
    size_t compound_node_size;
    size_t recording_header_size;
    size_t recording_length_scale_offset;
    uint32_t tree_stack_size;
    uint32_t rec_magic;
    uint16_t rec_version_major;
    uint8_t rec_op_step;
    uint8_t rec_op_destroy_world;
    uint32_t max_manifold_points;
    uint32_t max_shapes;
    float min_scale;
    float linear_slop_per_meter;
    float speculative_distance_per_meter;
    float max_aabb_margin_per_meter;
    float huge_per_meter;
    float huge;
    uint8_t compiled_validation;
    uint8_t compiled_double_precision;
} BoxdddNativeAbi;

BoxdddNativeAbi boxddd_sys_native_abi(void) {
    // Static initialization makes any accidental runtime getter a compile error.
    static const BoxdddNativeAbi abi = {
        .body_size = sizeof(b3Body),
        .body_sim_size = sizeof(b3BodySim),
        .body_state_size = sizeof(b3BodyState),
        .shape_size = sizeof(b3Shape),
        .aabb_size = sizeof(b3AABB),
        .contact_size = sizeof(b3Contact),
        .island_size = sizeof(b3Island),
        .tree_node_size = sizeof(b3TreeNode),
        .set_item_size = sizeof(b3SetItem),
        .height_field_header_size = sizeof(b3HeightFieldData),
        .mesh_header_size = sizeof(b3MeshData),
        .mesh_node_size = sizeof(b3MeshNode),
        .qh_vertex_size = sizeof(b3QHVertex),
        .compound_header_size = sizeof(b3CompoundData),
        .compound_child_size = sizeof(b3MeshInstance),
        .compound_node_size = sizeof(b3TreeNode),
        .recording_header_size = sizeof(b3RecHeader),
        .recording_length_scale_offset = offsetof(b3RecHeader, lengthScale),
        .tree_stack_size = B3_TREE_STACK_SIZE,
        .rec_magic = B3_REC_MAGIC,
        .rec_version_major = B3_REC_VERSION_MAJOR,
        .rec_op_step = b3_recOpStep,
        .rec_op_destroy_world = b3_recOpDestroyWorld,
        .max_manifold_points = B3_MAX_MANIFOLD_POINTS,
        .max_shapes = B3_MAX_SHAPES,
        .min_scale = B3_MIN_SCALE,
        // Meter coefficients from constants.h. The scaled macros read process state.
        .linear_slop_per_meter = 0.005f,
        .speculative_distance_per_meter = 4.0f * 0.005f,
        .max_aabb_margin_per_meter = 0.05f,
        .huge_per_meter = BOXDDD_EXPECT_DOUBLE ? 1.0e9f : 1.0e5f,
        .huge = BOXDDD_EXPECT_DOUBLE ? 1.0e9f : 1.0e5f,
        .compiled_validation = B3_ENABLE_VALIDATION != 0,
        .compiled_double_precision = sizeof(b3Pos) == 3 * sizeof(double),
    };
    return abi;
}
