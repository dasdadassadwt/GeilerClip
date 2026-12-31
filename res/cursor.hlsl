// The mouse pointer on top of the captured picture. Compiled with fxc, see tools/shaders.sh.
cbuffer Place : register(b0) { float4 box; };
Texture2D tex : register(t0);
struct V { float4 pos : SV_Position; float2 uv : TEXCOORD; };
V vs(uint i : SV_VertexID) { V o; o.uv = float2(i & 1, i >> 1); o.pos = float4(lerp(box.xy, box.zw, o.uv), 0, 1); return o; }
float4 ps(V v) : SV_Target { uint w, h; tex.GetDimensions(w, h); return tex.Load(int3(v.uv * float2(w, h), 0)); }
