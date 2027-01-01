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

// DirectComposition blends the real desktop through the face. Keep the bent
// image at the rim, where a second, straight contour would look like a ghost.
float4 glass(float3 scene, float mask, float shadow, float rim, float light, float2 opacity, float shade) {
    float luma = dot(scene, float3(.213, .715, .072));
    // Compress bright backdrops under white labels without shifting their hue.
    scene /= 1 + shade * luma * luma * (1 - rim * rim);
    scene += .035 * (1 - luma) + light;
    float face = lerp(opacity.x, opacity.y, smoothstep(.4, .85, luma));
    float alpha = mask * lerp(face, 1, smoothstep(0, .75, rim));
    return float4(saturate(scene) * alpha, alpha + shadow * (1 - mask));
}

float4 dock(Vertex v) : SV_TARGET {
    uint w, h;
    backdrop.GetDimensions(w,h);
    float2 extent = float2(w,h) * (124.0 / h);
    float2 p = (v.uv - 0.5) * extent - float2(0,17);
    float2 halfSize = float2(extent.x * 0.5 - 10,41);
    float2 q = abs(p) - halfSize + 25;
    float d = 25 - length(max(q,0)) - min(0,max(q.x,q.y));
    float aa = max(fwidth(d),0.3);
    float mask = smoothstep(-aa*0.5,aa*0.5,d);
    float shadow = 0.32 * smoothstep(-9,1,d);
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
    c=lerp(c,blur/16,.72-.48*edge);
    float sheen=abs(dot(normal,float2(.48,.877)));
    float light=(.24+.50*pow(sheen,5))*exp(-max(0,d)*1.45)+.10*edge-.16*edge*(1-edge)+.08*saturate(.5-p.y/82);
    return glass(c,mask,shadow,edge,light,float2(.35,.46),.26);
}

float4 panelGlass(Vertex v, float2 extent, float2 center, float2 halfSize, float radius, float2 opacity, float spread) {
    float2 p = v.uv * extent;
    float2 local = p-center;
    float2 q = abs(local)-halfSize+radius;
    float d = radius-length(max(q,0))-min(0,max(q.x,q.y));
    uint w,h;
    backdrop.GetDimensions(w,h);
    float aa = extent.y/h;
    float mask = smoothstep(-aa*.5,aa*.5,d);
    float shadow = .39*smoothstep(-10,1,d);
    if (mask==0) return float4(0,0,0,shadow);
    float2 n = sign(local)*max(q,0)/max(0.01,length(max(q,0)));
    float rim = saturate(1-d/min(10,radius*.67));
    float2 uv = v.uv + (local*float2(.06,.18)*(1-rim)-15*n*rim*rim)/extent;
    float2 split = n*rim*.92/extent;
    float3 c = float3(backdrop.SampleLevel(linearClamp,uv+split,0).r,
                      backdrop.SampleLevel(linearClamp,uv,0).g,
                      backdrop.SampleLevel(linearClamp,uv-split,0).b);
    float3 blur=0;
    [unroll] for(int i=0;i<16;++i) {
        float a=i*2.399963;
        blur+=backdrop.SampleLevel(linearClamp,uv+float2(cos(a),sin(a))*sqrt(i+.5)*spread/extent,0).rgb;
    }
    c=lerp(c,blur/16,.91-.65*rim);
    float sheen=abs(dot(n,float2(.48,.877)));
    float light=(.1+.57*pow(sheen,5))*exp(-max(0,d)*1.8)+.09*rim-.19*rim*(1-rim);
    return glass(c,mask,shadow,rim,light,opacity,2.15);
}

float4 search(Vertex v) : SV_TARGET {
    return panelGlass(v, float2(668,510), float2(334,255), float2(322,243), 34, float2(.77,.86), 3.4);
}

float4 controls(Vertex v) : SV_TARGET {
    const float2 extent = float2(316,508);
    float2 p = v.uv * extent;
    float2 center, halfSize;
    float radius;
    if (p.y < 158) {
        bool media = p.x >= 158;
        center = media ? float2(234,82) : float2(82, p.y < 82 ? 44 : 120);
        halfSize = float2(70,media ? 70 : 32);
        radius = media ? 31 : 32;
    } else if (p.y < 310) {
        bool focus = p.y >= 234 && p.x >= 158;
        center = float2(focus ? 234 : 44+76*clamp(floor((p.x-6)/76),0,3),p.y < 234 ? 196 : 272);
        halfSize = float2(focus ? 70 : 32,32);
        radius = 32;
    } else if (p.y < 466) {
        center = float2(158,p.y < 386 ? 348 : 424);
        halfSize = float2(146,32);
        radius = 21;
    } else {
        center = float2(158,484);
        halfSize = float2(80,12);
        radius = 12;
    }
    return panelGlass(v, extent, center, halfSize, radius, float2(.55,.78), 1.4);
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
    float light = dot(n, float2(-0.52, -0.854));
    float glint = (0.08 + 0.61 * pow(abs(light), 4)) * exp(-max(0, d) * 1.7);
    glint += 0.10 * saturate(light) * rim - 0.11 * rim * (1 - rim);
    float4 face = glass(color, mask, shadow, rim, glint, float2(.55,.78), 2.15);

    // Original aperture mark, drawn in logical pixels.
    float2 b = p + float2(38, 0);
    float disc = smoothstep(18.5, 17.5, length(b));
    float orbit = abs(length(b) - 8.5);
    float mark = max(smoothstep(1.45, 0.45, orbit), smoothstep(4.6, 3.6, length(b - float2(3, -3))));
    return lerp(face, lerp(float4(1, 1, 1, 1), float4(0.03, 0.42, 0.95, 1), mark), disc);
}
