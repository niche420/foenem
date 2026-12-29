// Shaders for the grid renderer: coloured lines through a camera.
//
// Compile from crates/render/shaders and commit the .spv files:
//
//   slangc grid.slang -target spirv -entry vsMain -stage vertex   -o grid.vert.spv
//   slangc grid.slang -target spirv -entry fsMain -stage fragment -o grid.frag.spv

// The view-projection matrix as four columns. Spelling the multiply out
// below avoids any doubt about how a matrix type is laid out in memory.
struct PushConstants
{
    float4 col0;
    float4 col1;
    float4 col2;
    float4 col3;
};

[[vk::push_constant]] ConstantBuffer<PushConstants> pc;

struct VsIn
{
    float3 pos : POSITION;
    float3 color : COLOR0;
};

struct VsOut
{
    float4 position : SV_Position;
    float3 color : COLOR0;
};

[shader("vertex")]
VsOut vsMain(VsIn v)
{
    VsOut o;
    o.position = pc.col0 * v.pos.x + pc.col1 * v.pos.y + pc.col2 * v.pos.z + pc.col3;
    o.color = v.color;
    return o;
}

[shader("fragment")]
float4 fsMain(VsOut i) : SV_Target
{
    return float4(i.color, 1.0);
}
