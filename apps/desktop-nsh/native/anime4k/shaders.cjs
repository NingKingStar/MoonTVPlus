// Extract the exact CNNx2M convolution weights from the project's locked dependency.
// WGSL matrices have column constructors; HLSL's constructor is row-major,
// so mul(vector, matrix) reproduces WGSL's matrix * vector.
const fs = require("node:fs");
const path = require("node:path");
global.self = globalThis;
global.GPUTextureUsage = {};
global.GPUShaderStage = {};
const { CNNx2M } = require("anime4k-webgpu");
const shaders = [];
const texture = {width: 32, height: 24, createView() { return {}; }};
const device = new Proxy({
    createShaderModule({code}) { shaders.push(code); return {}; },
    createTexture({size}) { return {...texture, width:size[0], height:size[1]}; },
}, {get(object, key) { return object[key] || (() => ({})); }});
new CNNx2M({device,inputTexture:texture});
const out = process.argv[2];
if (shaders.length !== 11) throw Error("Unexpected CNNx2M pass count");
for (const [i, source] of shaders.slice(0,8).entries()) {
    const names = [...source.matchAll(/@binding\((\d+)\) var (\w+): texture_2d/g)];
    let code = names.map(([,n,name]) => `Texture2D<float4> ${name} : register(t${n});`).join("\n");
    code += "\nRWTexture2D<float4> outputTex : register(u0);\n";
    const funcs = [...source.matchAll(/fn (go?_\d+)\(pos: vec2u(.*?)\) -> vec4f \{\s*return (.*?);\s*\}/gs)];
    for (const [,name,args,expr] of funcs) {
        const raw=expr.match(/textureLoad\((\w+),/);
        if (!raw) throw Error(name);
        const pos=args ? "int2(pos)+int2(x_off,y_off)" : "int2(pos)";
        let v=`${raw[1]}.Load(int3(${pos},0))`;
        if (expr.startsWith("max4")) v=`max(${expr.includes("-textureLoad") ? "-" : ""}${v},0.0)`;
        code += `float4 ${name}(uint2 pos${args ? ", int x_off, int y_off" : ""}){return ${v};}\n`;
    }
    code += "[numthreads(8,8,1)] void main(uint3 pixel:SV_DispatchThreadID){uint2 dim;outputTex.GetDimensions(dim.x,dim.y);if(any(pixel.xy>=dim))return;float4 result=0;\n";
    let terms=0;
    for(const [,rhs] of source.matchAll(/result \+= (.*?);/g)) {
        const m=rhs.match(/^mat4x4<f32>\((.*?)\) \* (.*)$/);
        if (m) code+=`result += mul(${m[2]},float4x4(${m[1]}));\n`;
        else if(rhs.startsWith("vec4f(")) code+=`result += ${rhs.replace("vec4f","float4")};\n`;
        else throw Error(rhs);
        terms++;
    }
    if(!funcs.length || terms<2) throw Error("Missing convolution coefficients");
    code += "outputTex[pixel.xy]=result;}";
    fs.writeFileSync(path.join(out,`pass${i}.hlsl`),code);
}
