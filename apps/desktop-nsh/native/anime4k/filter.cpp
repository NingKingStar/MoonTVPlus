#include <d3d11.h>
#include <wrl/client.h>
#include <array>
#include <cstdint>
#include <cmath>
#include <new>
#include "bytecode.h"
using Microsoft::WRL::ComPtr;
namespace {
struct Failure { HRESULT error; };
void check(HRESULT hr) { if(FAILED(hr)) throw Failure{hr}; }
struct Texture {
    ComPtr<ID3D11Texture2D> tex;
    ComPtr<ID3D11ShaderResourceView> read;
    ComPtr<ID3D11UnorderedAccessView> write;
};
struct Pipeline {
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> immediate, recorder;
    ComPtr<ID3D11CommandList> commands;
    ComPtr<ID3D11Texture2D> input;
    Texture output;
    std::array<ComPtr<ID3D11ComputeShader>,10> shaders;
    ComPtr<ID3D11SamplerState> linear;
    ComPtr<ID3D11Query> clock,start,end;
    bool measuring=false;
    double lastMs=0;
    unsigned scale=0;

    Texture allocate(UINT w,UINT h,DXGI_FORMAT format) {
        Texture t; D3D11_TEXTURE2D_DESC d{};
        d.Width=w; d.Height=h; d.MipLevels=d.ArraySize=d.SampleDesc.Count=1;
        d.Format=format; d.BindFlags=D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_UNORDERED_ACCESS;
        check(device->CreateTexture2D(&d,nullptr,&t.tex));
        check(device->CreateShaderResourceView(t.tex.Get(),nullptr,&t.read));
        check(device->CreateUnorderedAccessView(t.tex.Get(),nullptr,&t.write));
        return t;
    }
    void dispatch(unsigned pass,ID3D11ShaderResourceView* const* inputs,unsigned count,
                  const Texture& out,UINT width,UINT height) {
        recorder->CSSetShader(shaders[pass].Get(),nullptr,0);
        recorder->CSSetShaderResources(0,count,inputs);
        recorder->CSSetUnorderedAccessViews(0,1,out.write.GetAddressOf(),nullptr);
        recorder->Dispatch((width+7)/8,(height+7)/8,1);
        ID3D11ShaderResourceView* empty[8]={};
        ID3D11UnorderedAccessView* unbound=nullptr;
        recorder->CSSetShaderResources(0,count,empty);
        recorder->CSSetUnorderedAccessViews(0,1,&unbound,nullptr);
    }
    Texture upscale(ID3D11ShaderResourceView* original,UINT w,UINT h) {
        std::array<Texture,8> layers;
        std::array<ID3D11ShaderResourceView*,7> readings{};
        for(unsigned i=0;i<8;i++) {
            layers[i]=allocate(w,h,DXGI_FORMAT_R16G16B16A16_FLOAT);
            auto inputView=i==0 ? original : layers[i-1].read.Get();
            dispatch(i,i==7 ? readings.data() : &inputView,i==7 ? 7 : 1,layers[i],w,h);
            if(i<7) readings[i]=layers[i].read.Get();
        }
        Texture result=allocate(w*2,h*2,DXGI_FORMAT_R8G8B8A8_UNORM);
        ID3D11ShaderResourceView* inputs[]={original,layers[7].read.Get()};
        dispatch(8,inputs,2,result,w*2,h*2);
        return result;
    }
    void prepare(ID3D11Texture2D* source,unsigned pct) {
        D3D11_TEXTURE2D_DESC d; source->GetDesc(&d);
        if(pct!=150 && pct!=200 && pct!=300 && pct!=400) throw Failure{E_INVALIDARG};
        const uint64_t pixels=uint64_t(d.Width)*d.Height;
        const UINT ow=UINT((uint64_t(d.Width)*pct+50)/100), oh=UINT((uint64_t(d.Height)*pct+50)/100);
        const uint64_t bytes=pixels*(pct>200 ? 400 : 80)+uint64_t(ow)*oh*4;
        if(!pixels || bytes>384ull*1024*1024 || ow>16384 || oh>16384) throw Failure{E_OUTOFMEMORY};
        input=source; scale=pct;
        source->GetDevice(&device);
        if(device->GetFeatureLevel()<D3D_FEATURE_LEVEL_11_0) throw Failure{DXGI_ERROR_UNSUPPORTED};
        device->GetImmediateContext(&immediate);
        check(device->CreateDeferredContext(0,&recorder));
        for(unsigned i=0;i<shaders.size();i++) check(device->CreateComputeShader(programs[i].data,programs[i].size,nullptr,&shaders[i]));
        D3D11_SAMPLER_DESC sampler{};sampler.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;
        sampler.AddressU=sampler.AddressV=sampler.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;
        sampler.MaxLOD=D3D11_FLOAT32_MAX;sampler.ComparisonFunc=D3D11_COMPARISON_NEVER;
        check(device->CreateSamplerState(&sampler,&linear));
        recorder->CSSetSamplers(0,1,linear.GetAddressOf());
        ComPtr<ID3D11ShaderResourceView> original;
        check(device->CreateShaderResourceView(source,nullptr,&original));
        auto twice=upscale(original.Get(),d.Width,d.Height);
        auto result=pct>200 ? upscale(twice.read.Get(),d.Width*2,d.Height*2) : twice;
        if(pct==150 || pct==300) {
            output=allocate(ow,oh,DXGI_FORMAT_R8G8B8A8_UNORM);
            dispatch(9,result.read.GetAddressOf(),1,output,ow,oh);
        } else output=result;
        check(recorder->FinishCommandList(FALSE,&commands));
        D3D11_QUERY_DESC query{D3D11_QUERY_TIMESTAMP_DISJOINT,0};
        check(device->CreateQuery(&query,&clock));
        query.Query=D3D11_QUERY_TIMESTAMP;
        check(device->CreateQuery(&query,&start));
        check(device->CreateQuery(&query,&end));
    }
    void draw() {
        if(measuring) {
            D3D11_QUERY_DATA_TIMESTAMP_DISJOINT frequency{};
            UINT64 a=0,b=0;
            if(immediate->GetData(clock.Get(),&frequency,sizeof(frequency),D3D11_ASYNC_GETDATA_DONOTFLUSH)==S_OK &&
               immediate->GetData(start.Get(),&a,sizeof(a),D3D11_ASYNC_GETDATA_DONOTFLUSH)==S_OK &&
               immediate->GetData(end.Get(),&b,sizeof(b),D3D11_ASYNC_GETDATA_DONOTFLUSH)==S_OK) {
                measuring=false;
                if(!frequency.Disjoint && frequency.Frequency && b>=a) lastMs=1000.*double(b-a)/double(frequency.Frequency);
            }
        }
        const bool sample=!measuring;
        if(sample){immediate->Begin(clock.Get());immediate->End(start.Get());}
        immediate->ExecuteCommandList(commands.Get(),TRUE);
        if(sample){immediate->End(end.Get());immediate->End(clock.Get());measuring=true;}
    }
};
}
extern "C" __declspec(dllexport) HRESULT anime_draw(void** state,ID3D11Texture2D* source,unsigned pct,
                                                     ID3D11Texture2D** output,double* gpuMs) noexcept {
    if(!state || !source || !output || !gpuMs) return E_POINTER;
    *output=nullptr;
    auto p=static_cast<Pipeline*>(*state);
    try {
        if(!p || p->input.Get()!=source || p->scale!=pct){
            delete p; *state=nullptr;
            p=new Pipeline{}; *state=p;
            p->prepare(source,pct);
        }
        p->draw(); *gpuMs=p->lastMs;
        return p->output.tex.CopyTo(output);
    } catch(const Failure& e){delete static_cast<Pipeline*>(*state);*state=nullptr;return e.error;}
      catch(...){delete static_cast<Pipeline*>(*state);*state=nullptr;return E_OUTOFMEMORY;}
}
extern "C" __declspec(dllexport) void anime_close(void* state) noexcept {delete static_cast<Pipeline*>(state);}
