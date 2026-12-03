// Offscreen only. No HWND, camera, microphone, or screen capture.
#include <d3d11.h>
#include <d2d1_1.h>
#include <wrl/client.h>
#include <vector>
#include <cmath>
#include <cstdio>
#include <algorithm>
#include <chrono>
using Microsoft::WRL::ComPtr;
extern "C" HRESULT anime_draw(void**,ID3D11Texture2D*,unsigned,ID3D11Texture2D**,double*);
extern "C" void anime_close(void*);
static void require(bool ok,const char* what) { if(!ok){fprintf(stderr,"%s\n",what);exit(1);} }
static void check(D3D_DRIVER_TYPE driver, unsigned w, unsigned h) {
    ComPtr<ID3D11Device> dev; ComPtr<ID3D11DeviceContext> ctx;
    const auto hr=D3D11CreateDevice(nullptr,driver,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        nullptr,0,D3D11_SDK_VERSION,&dev,nullptr,&ctx);
    if(FAILED(hr) && driver==D3D_DRIVER_TYPE_HARDWARE) {printf("No hardware adapter (%lx)\n",hr);return;}
    require(SUCCEEDED(hr),"D3D11 offscreen device");
    ComPtr<IDXGIDevice> dxgi;
    require(SUCCEEDED(dev.As(&dxgi)),"DXGI device");
    ComPtr<ID2D1Device> d2d;
    require(SUCCEEDED(D2D1CreateDevice(dxgi.Get(),nullptr,&d2d)),"D2D device");
    ComPtr<ID2D1DeviceContext> painter;
    require(SUCCEEDED(d2d->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE,&painter)),"D2D context");
    std::vector<unsigned> input(w*h);
    for(unsigned y=0;y<h;y++) for(unsigned x=0;x<w;x++)
        input[y*w+x]=x<y+12 ? 0xff202020 : 0xffe0e0e0;
    D3D11_TEXTURE2D_DESC desc{};desc.Width=w;desc.Height=h;
    desc.MipLevels=desc.ArraySize=desc.SampleDesc.Count=1;desc.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.BindFlags=D3D11_BIND_SHADER_RESOURCE|D3D11_BIND_RENDER_TARGET;
    D3D11_SUBRESOURCE_DATA initial{input.data(),w*4,0};
    ComPtr<ID3D11Texture2D> source;require(SUCCEEDED(dev->CreateTexture2D(&desc,&initial,&source)),"source");
    void* state=nullptr;
    for(unsigned scale:{150u,200u,300u,400u}) {
        double time=0;ComPtr<ID3D11Texture2D> out,staging;
        for(int repeat=0;repeat<4;repeat++) {
            out.Reset();
            const HRESULT draw=anime_draw(&state,source.Get(),scale,&out,&time);
            if(w==1280 && scale==400){
                require(draw==E_OUTOFMEMORY && !out && !state,"720p 4x rejects excess working set");
                puts("720p 4x budget fallback"); break;
            }
            require(SUCCEEDED(draw),"CNN dispatch");
            if(repeat==0) {
                ComPtr<IDXGISurface> surface;
                require(SUCCEEDED(out.As(&surface)),"filtered DXGI surface");
                D2D1_BITMAP_PROPERTIES1 props{};
                props.pixelFormat={DXGI_FORMAT_R8G8B8A8_UNORM,D2D1_ALPHA_MODE_IGNORE};
                props.dpiX=props.dpiY=96;
                ComPtr<ID2D1Bitmap1> bitmap;
                require(SUCCEEDED(painter->CreateBitmapFromDxgiSurface(surface.Get(),&props,&bitmap)),"NSH video bitmap import");
            }
            D3D11_TEXTURE2D_DESC d;out->GetDesc(&d);
            require(d.Width==w*scale/100 && d.Height==h*scale/100,"scaled dimensions");
            if(!staging) {
                d.Usage=D3D11_USAGE_STAGING; d.BindFlags=0; d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
                require(SUCCEEDED(dev->CreateTexture2D(&d,nullptr,&staging)),"readback");
            }
            ctx->CopyResource(staging.Get(),out.Get());
            D3D11_MAPPED_SUBRESOURCE m;
            require(SUCCEEDED(ctx->Map(staging.Get(),0,D3D11_MAP_READ,0,&m)),"map");
            unsigned difference=0;
            for(unsigned y=6;y<d.Height-6;y++) for(unsigned x=6;x<d.Width-6;x++) {
                const auto pixel=static_cast<const BYTE*>(m.pData)+m.RowPitch*y+x*4;
                const double sx=(x+.5)*100/scale-.5,sy=(y+.5)*100/scale-.5;
                const unsigned ix=(unsigned)sx,iy=(unsigned)sy;
                const auto lerp=[](double a,double b,double t){return a+(b-a)*t;};
                const double baseline=lerp(lerp(input[iy*w+ix]&255,input[iy*w+ix+1]&255,sx-ix),
                    lerp(input[(iy+1)*w+ix]&255,input[(iy+1)*w+ix+1]&255,sx-ix),sy-iy);
                if(std::abs(pixel[0]-baseline)>4)difference++;
                require(pixel[3]==255,"opaque video");
            }
            ctx->Unmap(staging.Get(),0);
            require(difference>40,"detail reconstruction differs from bilinear");
            if(repeat==3)printf("%s %u%% %ux%u changed=%u GPU=%.3fms\n",
                driver==D3D_DRIVER_TYPE_HARDWARE?"hardware":"WARP",scale,d.Width,d.Height,difference,time);
        }
    }
    anime_close(state);
}
int main(){
    check(D3D_DRIVER_TYPE_WARP,128,72);
    for(unsigned w:{128u,640u,1280u}) check(D3D_DRIVER_TYPE_HARDWARE,w,w*9/16);
}
