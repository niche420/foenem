// egui shaders for the Vulkan backend.
//
// Compile from crates/ui/shaders (commit the .spv files, so building the
// project does not need a shader compiler):
//
//   slangc egui.slang -target spirv -entry vsMain -stage vertex   -o egui.vert.spv
//   slangc egui.slang -target spirv -entry fsMain -stage fragment -o egui.frag.spv
//
// Each file has one entry point, which Vulkan sees under the name "main".
//
// Colour handling: the swapchain is UNORM and egui's textures are UNORM too,
// so everything stays in gamma space, which is what egui's own blending
// expects. Vertex colours and texels are premultiplied alpha, so the blend
// state is ONE / ONE_MINUS_SRC_ALPHA and there is no conversion in here.

struct PushConstants
{
    // Size of the window in egui points (physical pixels / pixels_per_point).
    float2 screenSize;
};

[[vk::push_constant]] ConstantBuffer<PushConstants> pc;

// Combined image + sampler, set 0, binding 0. One descriptor set per texture.
[[vk::binding(0, 0)]] Sampler2D<float4> tex;

// Matches egui::epaint::Vertex: pos (f32 x2), uv (f32 x2), color (4 x u8).
// The pipeline declares the colour as R8G8B8A8_UNORM, so it arrives as 0..1.
struct VsIn
{
    float2 pos : POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};

struct VsOut
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};

[shader("vertex")]
VsOut vsMain(VsIn v)
{
    VsOut o;
    // Points -> clip space. Vulkan's clip space has y pointing down, like
    // egui's, so there is no flip.
    float2 ndc = 2.0 * v.pos / pc.screenSize - 1.0;
    o.position = float4(ndc, 0.0, 1.0);
    o.uv = v.uv;
    o.color = v.color;
    return o;
}

[shader("fragment")]
float4 fsMain(VsOut i) : SV_Target
{
    return i.color * tex.Sample(i.uv);
}
