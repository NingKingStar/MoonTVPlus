// CNNx2M's DepthToSpace uses the same residual texture for all RGB channels.
Texture2D<float4> original : register(t0);
Texture2D<float4> residual : register(t1);
SamplerState linearClamp : register(s0);
RWTexture2D<float4> target : register(u0);
[numthreads(8,8,1)]
void main(uint3 pixel : SV_DispatchThreadID) {
    uint2 size;
    target.GetDimensions(size.x,size.y);
    if(any(pixel.xy >= size)) return;
    float3 base = original.SampleLevel(linearClamp,(pixel.xy + 0.5)/float2(size),0).rgb;
    uint channel = (pixel.y % 2)*2 + pixel.x % 2;
    float delta = residual.Load(int3(pixel.xy/2,0))[channel];
    target[pixel.xy] = float4(saturate(base + delta),1);
}
