Texture2D frame;
SamplerState linearClamp;

float4 vs(uint id : SV_VertexID, out float2 uv : TEXCOORD) : SV_Position {
    uv = float2(id & 1, id >> 1);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

float4 ps(float4 position : SV_Position, float2 uv : TEXCOORD) : SV_Target {
    return frame.Sample(linearClamp, uv);
}
