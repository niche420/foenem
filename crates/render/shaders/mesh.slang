// Shaders for lit meshes: one directional light plus ambient.
//
// Compile from crates/render/shaders and commit the .spv files:
//
//   slangc mesh.slang -target spirv -entry vsMain -stage vertex   -o mesh.vert.spv
//   slangc mesh.slang -target spirv -entry fsMain -stage fragment -o mesh.frag.spv

struct PushConstants
{
    // The view-projection matrix as four columns.
    float4 col0;
    float4 col1;
    float4 col2;
    float4 col3;
    // The direction the light travels, in world space (w unused).
    float4 lightDir;
    float4 baseColor;
};

[[vk::push_constant]] ConstantBuffer<PushConstants> pc;

struct VsIn
{
    float3 pos : POSITION;
    float3 normal : NORMAL;
};

struct VsOut
{
    float4 position : SV_Position;
    float3 normal : NORMAL;
};

[shader("vertex")]
VsOut vsMain(VsIn v)
{
    VsOut o;
    o.position = pc.col0 * v.pos.x + pc.col1 * v.pos.y + pc.col2 * v.pos.z + pc.col3;
    // Meshes sit in world space for now, so the normal needs no transform.
    o.normal = v.normal;
    return o;
}

[shader("fragment")]
float4 fsMain(VsOut i) : SV_Target
{
    float3 n = normalize(i.normal);
    float lambert = max(dot(n, -pc.lightDir.xyz), 0.0);
    float3 color = pc.baseColor.rgb * (0.22 + 0.78 * lambert);
    return float4(color, 1.0);
}
