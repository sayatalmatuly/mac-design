Texture2D backdrop : register(t0);
SamplerState linearClamp : register(s0);

struct Vertex {
    float4 position : SV_POSITION;
    float2 uv : TEXCOORD0;
};

Vertex vs(uint id : SV_VertexID) {
    Vertex v;
    v.uv = float2((id << 1) & 2, id & 2);
    v.position = float4(v.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return v;
}

static const float2 size = float2(164, 88);

float2 spine(float2 p) {
    return p - float2(clamp(p.x, -38, 38), 0);
}

float3 sampleAt(float2 p) {
    return backdrop.SampleLevel(linearClamp, p / size + 0.5, 0).rgb;
}

float4 dock(Vertex v) : SV_TARGET {
    uint w, h;
    backdrop.GetDimensions(w,h);
    float2 extent = float2(w,h) * (124.0 / h);
    float2 p = (v.uv - 0.5) * extent - float2(0,17);
    float2 halfSize = float2(extent.x * 0.5 - 10,41);
    float2 q = abs(p) - halfSize + 20;
    float d = 20 - length(max(q,0)) - min(0,max(q.x,q.y));
    float aa = max(fwidth(d),0.3);
    float mask = smoothstep(-aa*0.5,aa*0.5,d);
    float shadow = 0.45 * smoothstep(-9,1,d);
    float2 normal = -float2(ddx(d),ddy(d)) * h / 124.0;
    if (mask==0) return float4(0,0,0,shadow);
    float edge = saturate(1-d/10);
    float2 uv = v.uv + (float2(0,0.17*p.y)*(1-edge)-13*normal*edge*edge)/extent;
    float2 delta = 0.8*normal*edge/extent;
    float3 c = float3(backdrop.SampleLevel(linearClamp,uv+delta,0).r,
                      backdrop.SampleLevel(linearClamp,uv,0).g,
                      backdrop.SampleLevel(linearClamp,uv-delta,0).b);
    float3 blur = 0;
    [unroll] for (int i=0; i<16; ++i) {
        float a=i*2.399963;
        blur+=backdrop.SampleLevel(linearClamp,uv+float2(cos(a),sin(a))*sqrt(i+0.5)*1.4/extent,0).rgb;
    }
    c=lerp(c,blur/16,0.87-0.53*edge);
    c=lerp(c,float3(0.045,0.155,0.21),0.40);
    c+=(0.15+0.26*abs(normal.y))*exp(-max(0,d)*1.8)+0.055*edge;
    return float4(saturate(c)*mask,mask+shadow*(1-mask));
}

float4 ps(Vertex v) : SV_TARGET {
    float2 p = (v.uv - 0.5) * size;
    float2 n = spine(p);
    float r = length(n);
    n /= max(0.001, r);
    float d = 32 - r;
    float aa = max(0.25, fwidth(d));
    float mask = smoothstep(-0.5 * aa, 0.5 * aa, d);
    float shadow = 0.35 * smoothstep(40, 29, length(spine(p - float2(0, 3))));
    if (mask == 0) return float4(0, 0, 0, shadow);

    // The recessed face expands the image outward. The rounded rim bends it back.
    float rim = saturate(1 - d / 9);
    float slope = rim / sqrt(max(0.04, 1 - rim * rim));
    float2 q = p + p * float2(0.09, 0.22) * (1 - rim)
                 - n * (16 * slope / (1 + slope));
    float2 split = n * (0.85 * rim * rim);
    float3 color = float3(sampleAt(q + split).r, sampleAt(q).g, sampleAt(q - split).b);
    float3 blur = 0;
    [unroll] for (int i = 0; i < 16; ++i) {
        float angle = i * 2.399963;
        blur += sampleAt(q + float2(cos(angle), sin(angle)) * sqrt(i + 0.5) * 1.15);
    }
    color = lerp(color, blur / 16, 0.85 - 0.56 * rim);
    float shade = smoothstep(-24, -8, p.x) * smoothstep(26, 12, abs(p.y));
    color = lerp(color, float3(0.035, 0.102, 0.142), 0.32 + 0.26 * shade);
    float light = dot(n, float2(-0.52, -0.854));
    color += (0.08 + 0.61 * pow(abs(light), 4)) * exp(-max(0, d) * 1.7);
    color += 0.10 * saturate(light) * rim - 0.11 * rim * (1 - rim);

    // Original aperture mark, drawn in logical pixels.
    float2 b = p + float2(38, 0);
    float disc = smoothstep(18.5, 17.5, length(b));
    float orbit = abs(length(b) - 8.5);
    float mark = max(smoothstep(1.45, 0.45, orbit), smoothstep(4.6, 3.6, length(b - float2(3, -3))));
    color = lerp(color, lerp(float3(0.96, 0.99, 1), float3(0.03, 0.42, 0.95), mark), disc);
    return float4(saturate(color) * mask, mask + shadow * (1 - mask));
}
