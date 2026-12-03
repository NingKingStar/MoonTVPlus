Texture2D<float4> processed : register(t0);
SamplerState linearClamp : register(s0);
RWTexture2D<float4> target : register(u0);
[numthreads(8,8,1)]
void main(uint3 pixel : SV_DispatchThreadID) {
    uint2 size;
    target.GetDimensions(size.x,size.y);
    if(any(pixel.xy >= size)) return;
    target[pixel.xy] = processed.SampleLevel(linearClamp,(pixel.xy + 0.5)/float2(size),0);
}
