// The film pipeline on the GPU. The crystal model mirrors film.rs line for
// line, with the same hash and the same random streams, so the CPU copy can
// check these kernels and draw the grain microscope from the same crystals.

#include <metal_stdlib>
using namespace metal;

// These match the constants of the same names in film.rs.
constant uint SIZE_CLASSES = 32;
constant uint MAX_EMULSIONS = 3;
constant float TAIL_SERIES_BELOW = 2.0;
constant uint TAIL_SERIES_TERMS = 12;
constant float COUNT_EXACT_BELOW = 30.0;
constant uint COUNT_MAX = 100;
constant float GREY = 0.18;

// Chris Wellons' "lowbias32" integer hash.
static uint hash(uint x) {
    x ^= x >> 16;
    x *= 0x7FEB352Du;
    x ^= x >> 15;
    x *= 0x846CA68Bu;
    x ^= x >> 16;
    return x;
}

// Maps the top 24 bits to [0, 1).
static float unit_interval(uint bits) {
    return float(bits >> 8) * (1.0 / 16777216.0);
}

static uint crystal_stream(uint seed, uint x, uint y, uint stream_id) {
    uint bits = hash(seed);
    bits = hash(bits ^ x);
    bits = hash(bits ^ y);
    return hash(bits ^ stream_id);
}

// Bilinear sample of one plane at (x, y) in that plane's pixel
// coordinates, where pixel centres sit on whole numbers.
static float sample_plane(device const float *plane, uint width, uint height, float x, float y) {
    x = clamp(x, 0.0, float(width - 1));
    y = clamp(y, 0.0, float(height - 1));
    uint x0 = uint(x);
    uint y0 = uint(y);
    uint x1 = min(x0 + 1, width - 1);
    uint y1 = min(y0 + 1, height - 1);
    float fx = x - float(x0);
    float fy = y - float(y0);
    float top = mix(plane[y0 * width + x0], plane[y0 * width + x1], fx);
    float bottom = mix(plane[y1 * width + x0], plane[y1 * width + x1], fx);
    return mix(top, bottom, fy);
}

// ---------------------------------------------------------------------------
// Exposure

struct ExposeParams {
    uint width;
    uint height;
    uint layers;
    float exposure_scale;
    // Linear value at which the input clipped, or 0 if nothing clipped.
    float clip_level;
    // How much brighter than the clip level we guess clipped lights were.
    float clip_boost;
    float spectral[9];
};

// Turns linear scene RGB into the exposure each layer receives.
kernel void expose(
    device const float4 *scene [[buffer(0)]],
    device float *exposure [[buffer(1)]],
    constant ExposeParams &p [[buffer(2)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint index = gid.y * p.width + gid.x;
    float3 rgb = max(scene[index].rgb, 0.0);

    // A sensor (or a JPEG) stops at its clip level, but the lamp it clipped
    // on was usually far brighter, and halation depends on how much
    // brighter. This is a guess, not a measurement.
    if (p.clip_level > 0.0) {
        float peak = max(rgb.r, max(rgb.g, rgb.b));
        float clipped = smoothstep(0.9 * p.clip_level, p.clip_level, peak);
        rgb *= 1.0 + (p.clip_boost - 1.0) * clipped;
    }
    rgb *= p.exposure_scale;

    uint plane = p.width * p.height;
    for (uint layer = 0; layer < p.layers; layer++) {
        float3 row = float3(p.spectral[layer * 3], p.spectral[layer * 3 + 1], p.spectral[layer * 3 + 2]);
        // A film record narrower than the camera's channels can give a saturated
        // colour a negative prediction; no light is still no exposure.
        exposure[layer * plane + index] = max(0.0, dot(row, rgb));
    }
}

struct DownsampleParams {
    uint source_width;
    uint source_height;
    uint width;
    uint height;
    uint factor;
    uint layers;
};

// Box-averages `factor` x `factor` blocks of every layer.
kernel void downsample(
    device const float *source [[buffer(0)]],
    device float *destination [[buffer(1)]],
    constant DownsampleParams &p [[buffer(2)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint x_start = gid.x * p.factor;
    uint y_start = gid.y * p.factor;
    uint x_end = min(x_start + p.factor, p.source_width);
    uint y_end = min(y_start + p.factor, p.source_height);
    float count = float((x_end - x_start) * (y_end - y_start));
    uint source_plane = p.source_width * p.source_height;
    uint plane = p.width * p.height;

    for (uint layer = 0; layer < p.layers; layer++) {
        device const float *layer_source = source + layer * source_plane;
        float total = 0.0;
        for (uint y = y_start; y < y_end; y++) {
            for (uint x = x_start; x < x_end; x++) {
                total += layer_source[y * p.source_width + x];
            }
        }
        destination[layer * plane + gid.y * p.width + gid.x] = total / count;
    }
}

// ---------------------------------------------------------------------------
// Expected density, the input to the inhibitor model

struct ExpectedParams {
    uint width;
    uint height;
    uint layers;
    uint glow_width;
    uint glow_height;
    // Size of one pixel of this grid in glow pixels.
    float glow_scale;
    uint curve_steps;
    float curve_lowest_stop;
    float curve_step_stops;
};

// Reads a curve sampled against exposure at `steps` points spaced evenly in
// stops. See interpolate in film.rs.
static float curve_at(device const float *curve, float light, uint steps, float lowest_stop, float step_stops) {
    float stops = log2(max(light, 1e-12) / GREY);
    float step = clamp((stops - lowest_stop) / step_stops, 0.0, float(steps - 1));
    uint low = uint(step);
    uint high = min(low + 1, steps - 1);
    return mix(curve[low], curve[high], step - float(low));
}

// Looks up the density each layer would reach in a large neutral patch. The
// inhibitor model spreads it to find how much inhibitor reaches each pixel.
kernel void expected_density(
    device const float *exposure [[buffer(0)]],
    device const float *glow [[buffer(1)]],
    device const float *curves [[buffer(2)]],
    device float *expected [[buffer(3)]],
    constant ExpectedParams &p [[buffer(4)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint index = gid.y * p.width + gid.x;
    uint plane = p.width * p.height;
    uint glow_plane = p.glow_width * p.glow_height;
    float glow_x = (float(gid.x) + 0.5) * p.glow_scale - 0.5;
    float glow_y = (float(gid.y) + 0.5) * p.glow_scale - 0.5;

    for (uint layer = 0; layer < p.layers; layer++) {
        float light = exposure[layer * plane + index]
            + sample_plane(glow + layer * glow_plane, p.glow_width, p.glow_height, glow_x, glow_y);
        expected[layer * plane + index] = curve_at(
            curves + layer * p.curve_steps, light, p.curve_steps, p.curve_lowest_stop, p.curve_step_stops);
    }
}

// ---------------------------------------------------------------------------
// Development, one crystal at a time

struct Emulsion {
    float crystals_per_um2;
    float sensitivity;
    float dmax;
    float mean_area;
    float areas[SIZE_CLASSES];
};

struct DevelopParams {
    uint width;
    uint height;
    uint layers;
    uint seed;
    uint emulsion_counts[3];
    uint latent_threshold;
    float photons_per_um2_at_grey;
    float develop_rate;
    float sub_latent_rate;
    float fog_rate;
    float growth_rate;
    float time;
    float pixel_area_um2;
    uint glow_width;
    uint glow_height;
    // Full-resolution pixels per glow pixel.
    float glow_factor;
    uint inhibition_width;
    uint inhibition_height;
    float inhibition_factor;
    uint first_row;
    uint curve_steps;
    float curve_lowest_stop;
    float curve_step_stops;
};

static float starting_rate(float photons, constant DevelopParams &p) {
    float threshold = float(p.latent_threshold);
    float relative;
    if (photons >= threshold) {
        relative = photons - threshold + 1.0;
    } else if (photons >= threshold - 1.0) {
        relative = p.sub_latent_rate;
    } else {
        relative = p.fog_rate;
    }
    return p.develop_rate * relative;
}

// Chance that a Poisson count is `threshold` or more. See poisson_tail in
// film.rs.
static float poisson_tail(float mean, uint threshold) {
    float chance_of_count = exp(-mean);
    if (mean >= TAIL_SERIES_BELOW) {
        float fallen_short = 0.0;
        for (uint count = 0; count < threshold; count++) {
            fallen_short += chance_of_count;
            chance_of_count *= mean / float(count + 1);
        }
        return 1.0 - fallen_short;
    }
    for (uint count = 1; count <= threshold; count++) {
        chance_of_count *= mean / float(count);
    }
    float tail = 0.0;
    for (uint count = threshold + 1; count <= threshold + TAIL_SERIES_TERMS; count++) {
        tail += chance_of_count;
        chance_of_count *= mean / float(count);
    }
    return tail;
}

// Chance that a crystal starts to develop, given the photons it is expected
// to absorb. See starting_probability in film.rs.
static float starting_probability(float mean_photons, float remaining_speed, constant DevelopParams &p) {
    uint threshold = p.latent_threshold;
    float pace = remaining_speed * p.time;

    float fallen_short = 0.0;
    float chance_of_count = exp(-mean_photons);
    for (uint count = 0; count < threshold; count++) {
        fallen_short += chance_of_count * (1.0 - exp(-starting_rate(float(count), p) * pace));
        chance_of_count *= mean_photons / float(count + 1);
    }

    float unstarted = exp(-p.develop_rate * pace);
    float yet_to_start = pow(unstarted, 1.0 - float(threshold))
        * exp(-mean_photons * (1.0 - unstarted))
        * poisson_tail(mean_photons * unstarted, threshold);
    return max(fallen_short + poisson_tail(mean_photons, threshold) - yet_to_start, 0.0);
}

// Draws a count from a Poisson distribution. See poisson_count in film.rs.
static uint poisson_count(float mean, uint bits) {
    if (mean < COUNT_EXACT_BELOW) {
        float u = unit_interval(bits);
        float chance = exp(-mean);
        float cumulative = chance;
        uint count = 0;
        while (u > cumulative && count < COUNT_MAX) {
            count += 1;
            chance *= mean / float(count);
            cumulative += chance;
        }
        return count;
    }
    float first = max(unit_interval(hash(bits ^ 0x68E31DA4u)), 1e-7);
    float second = unit_interval(hash(bits ^ 0xB5297A4Du));
    float normal = sqrt(-2.0 * log(first)) * cos(2.0 * M_PI_F * second);
    return uint(max(mean + sqrt(mean) * normal + 0.5, 0.0));
}

// One thread develops every crystal of one layer behind one pixel, size
// class by size class. The grid
// covers a band of rows starting at `first_row`, so no single command
// buffer runs long enough to trip the GPU watchdog.
kernel void develop(
    device const float *exposure [[buffer(0)]],
    device const float *glow [[buffer(1)]],
    device const float *inhibition [[buffer(2)]],
    device const float *neutral_inhibition [[buffer(3)]],
    device const Emulsion *emulsions [[buffer(4)]],
    device float *density [[buffer(5)]],
    constant DevelopParams &p [[buffer(6)]],
    uint3 gid [[thread_position_in_grid]])
{
    uint x = gid.x;
    uint y = gid.y + p.first_row;
    uint layer = gid.z;
    if (x >= p.width || y >= p.height || layer >= p.layers) {
        return;
    }
    uint plane = p.width * p.height;
    uint index = y * p.width + x;

    float glow_x = (float(x) + 0.5) / p.glow_factor - 0.5;
    float glow_y = (float(y) + 0.5) / p.glow_factor - 0.5;
    float light = exposure[layer * plane + index] + sample_plane(
        glow + layer * p.glow_width * p.glow_height, p.glow_width, p.glow_height, glow_x, glow_y);

    float inhibition_x = (float(x) + 0.5) / p.inhibition_factor - 0.5;
    float inhibition_y = (float(y) + 0.5) / p.inhibition_factor - 0.5;
    // Inhibition is counted from what a large neutral patch given this
    // light would have. See Site in film.rs.
    float slowing = sample_plane(
        inhibition + layer * p.inhibition_width * p.inhibition_height,
        p.inhibition_width, p.inhibition_height, inhibition_x, inhibition_y)
        - curve_at(
            neutral_inhibition + layer * p.curve_steps, light,
            p.curve_steps, p.curve_lowest_stop, p.curve_step_stops);

    float remaining_speed = max(1.0 - slowing, 0.05);
    // Dye per started crystal, as a multiple of what standard development
    // (time 1) of a large neutral patch gives. See relative_growth in
    // film.rs.
    float relative_growth = (1.0 - exp(-p.growth_rate * remaining_speed * p.time)) / (1.0 - exp(-p.growth_rate));
    float total = 0.0;
    for (uint e = 0; e < p.emulsion_counts[layer]; e++) {
        device const Emulsion &emulsion = emulsions[layer * MAX_EMULSIONS + e];
        uint stream = crystal_stream(p.seed, x, y, layer * 16 + e);
        float expected_count = emulsion.crystals_per_um2 * p.pixel_area_um2;
        float expected_per_class = expected_count / float(SIZE_CLASSES);
        float photons_per_um2 = light / GREY * p.photons_per_um2_at_grey * emulsion.sensitivity;
        float density_per_um2 = emulsion.dmax / (emulsion.mean_area * expected_count) * relative_growth;

        for (uint class_index = 0; class_index < SIZE_CLASSES; class_index++) {
            uint bits = hash(stream ^ (class_index * 0x9E3779B9u));
            float area = emulsion.areas[class_index];
            float probability = starting_probability(photons_per_um2 * area, remaining_speed, p);
            uint developed = poisson_count(expected_per_class * probability, bits);
            total += float(developed) * area * density_per_um2;
        }
    }
    density[layer * plane + index] = total;
}

// ---------------------------------------------------------------------------
// Blurs: light scattering in the emulsion, over each layer's exposure, and
// the scanner's optics, a separable Gaussian over each layer's density

struct BlurParams {
    uint width;
    uint height;
    uint layers;
    uint radius;
};

kernel void blur_rows(
    device const float *source [[buffer(0)]],
    device float *destination [[buffer(1)]],
    device const float *weights [[buffer(2)]],
    constant BlurParams &p [[buffer(3)]],
    uint3 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height || gid.z >= p.layers) {
        return;
    }
    device const float *row = source + gid.z * p.width * p.height + gid.y * p.width;
    float total = 0.0;
    for (int offset = -int(p.radius); offset <= int(p.radius); offset++) {
        int x = clamp(int(gid.x) + offset, 0, int(p.width) - 1);
        total += row[x] * weights[offset + int(p.radius)];
    }
    destination[gid.z * p.width * p.height + gid.y * p.width + gid.x] = total;
}

kernel void blur_columns(
    device const float *source [[buffer(0)]],
    device float *destination [[buffer(1)]],
    device const float *weights [[buffer(2)]],
    constant BlurParams &p [[buffer(3)]],
    uint3 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height || gid.z >= p.layers) {
        return;
    }
    device const float *layer = source + gid.z * p.width * p.height;
    float total = 0.0;
    for (int offset = -int(p.radius); offset <= int(p.radius); offset++) {
        int y = clamp(int(gid.y) + offset, 0, int(p.height) - 1);
        total += layer[y * p.width + gid.x] * weights[offset + int(p.radius)];
    }
    destination[gid.z * p.width * p.height + gid.y * p.width + gid.x] = total;
}

// Spreads each pixel's light over the pixels around it. `weights` holds a
// square of 2 * radius + 1 pixels a side for each layer, row by row. The
// squares are not separable.
kernel void scatter(
    device const float *source [[buffer(0)]],
    device float *destination [[buffer(1)]],
    device const float *weights [[buffer(2)]],
    constant BlurParams &p [[buffer(3)]],
    uint3 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height || gid.z >= p.layers) {
        return;
    }
    device const float *layer = source + gid.z * p.width * p.height;
    int radius = int(p.radius);
    int side = 2 * radius + 1;
    device const float *square = weights + gid.z * side * side;
    float total = 0.0;
    for (int down = -radius; down <= radius; down++) {
        int y = clamp(int(gid.y) + down, 0, int(p.height) - 1);
        device const float *row = square + (down + radius) * side;
        for (int across = -radius; across <= radius; across++) {
            int x = clamp(int(gid.x) + across, 0, int(p.width) - 1);
            total += layer[y * p.width + x] * row[across + radius];
        }
    }
    destination[gid.z * p.width * p.height + gid.y * p.width + gid.x] = total;
}

// ---------------------------------------------------------------------------
// Scan and print

struct ScanParams {
    uint width;
    uint height;
    uint layers;
    float crosstalk[9];
    // Scanner density of a middle-grey patch, per channel.
    float grey_density[3];
    // Scanner density per decade of exposure around middle grey.
    float gamma[3];
    // Scanner density of unexposed film (base plus fog), per channel.
    float fog_density[3];
    // Print exposure in decades: positive is brighter.
    float print_offset;
    // Slope of the print curve, in natural-log units per decade.
    float print_slope;
};

static float srgb_encode(float linear) {
    linear = clamp(linear, 0.0, 1.0);
    return linear <= 0.0031308 ? 12.92 * linear : 1.055 * pow(linear, 1.0 / 2.4) - 0.055;
}

// Reads the negative the way a scanner does, then prints it: each channel's
// density goes back to an estimate of the log exposure, and an S-shaped
// paper curve turns that into display values.
kernel void scan(
    device const float *density [[buffer(0)]],
    device float4 *output [[buffer(1)]],
    constant ScanParams &p [[buffer(2)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint index = gid.y * p.width + gid.x;
    uint plane = p.width * p.height;

    float3 dye;
    if (p.layers == 1) {
        dye = float3(density[index]);
    } else {
        dye = float3(density[index], density[plane + index], density[2 * plane + index]);
    }
    float3 scanned = float3(
        dot(float3(p.crosstalk[0], p.crosstalk[1], p.crosstalk[2]), dye),
        dot(float3(p.crosstalk[3], p.crosstalk[4], p.crosstalk[5]), dye),
        dot(float3(p.crosstalk[6], p.crosstalk[7], p.crosstalk[8]), dye));

    float3 grey = float3(p.grey_density[0], p.grey_density[1], p.grey_density[2]);
    float3 gamma = float3(p.gamma[0], p.gamma[1], p.gamma[2]);
    float3 fog = float3(p.fog_density[0], p.fog_density[1], p.fog_density[2]);
    float3 log_exposure = (scanned - grey) / gamma + p.print_offset;
    float3 fog_exposure = (fog - grey) / gamma + p.print_offset;

    // A logistic curve in log exposure, placed so that middle grey prints
    // at a reflectance of 0.18.
    float midpoint = log(1.0 / GREY - 1.0) / p.print_slope;
    float3 reflectance = 1.0 / (1.0 + exp(-p.print_slope * (log_exposure - midpoint)));

    // The scanner sets its black point on unexposed film, so the fog prints
    // as black even when the print exposure is raised.
    float3 floor_reflectance = 1.0 / (1.0 + exp(-p.print_slope * (fog_exposure - midpoint)));
    reflectance = max(reflectance - floor_reflectance, 0.0) / (1.0 - floor_reflectance);

    output[index] = float4(
        srgb_encode(reflectance.r), srgb_encode(reflectance.g), srgb_encode(reflectance.b), 1.0);
}

// ---------------------------------------------------------------------------
// The negative itself

// These match SAMPLES in print.rs.
constant uint PRINT_SAMPLES = 36;

struct PrintParams {
    uint width;
    uint height;
    float dye_density[3][PRINT_SAMPLES];
    float base_density[PRINT_SAMPLES];
    float exposure_weight[3][PRINT_SAMPLES];
    float print_midpoint[3];
    float print_slope;
    float print_range[3];
    float print_dye[3][PRINT_SAMPLES];
    float view_weight[3][PRINT_SAMPLES];
};

// Prints the negative onto colour paper or print film and looks at the
// print, one wavelength at a time. print.rs explains the tables.
kernel void optical_print(
    device const float *density [[buffer(0)]],
    device float4 *output [[buffer(1)]],
    constant PrintParams &p [[buffer(2)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint index = gid.y * p.width + gid.x;
    uint plane = p.width * p.height;
    float3 dye = float3(density[index], density[plane + index], density[2 * plane + index]);

    // The printer's light through the negative, as each print layer sees
    // it.
    float3 exposure = float3(0.0);
    for (uint i = 0; i < PRINT_SAMPLES; i++) {
        float3 unit = float3(p.dye_density[0][i], p.dye_density[1][i], p.dye_density[2][i]);
        float transmitted = exp10(-(dot(dye, unit) + p.base_density[i]));
        exposure += transmitted * float3(p.exposure_weight[0][i], p.exposure_weight[1][i], p.exposure_weight[2][i]);
    }
    float3 log_exposure = log10(max(exposure, float3(1e-12)));
    float3 midpoint = float3(p.print_midpoint[0], p.print_midpoint[1], p.print_midpoint[2]);
    float3 range = float3(p.print_range[0], p.print_range[1], p.print_range[2]);
    float3 print = range / (1.0 + exp(-p.print_slope * (log_exposure - midpoint)));

    // The light the print reflects (paper) or lets through (film) under
    // its viewing light, as Display P3. P3 shares sRGB's transfer curve, so
    // srgb_encode encodes it too.
    float3 rgb = float3(0.0);
    for (uint i = 0; i < PRINT_SAMPLES; i++) {
        float3 unit = float3(p.print_dye[0][i], p.print_dye[1][i], p.print_dye[2][i]);
        float passed = exp10(-dot(print, unit));
        rgb += passed * float3(p.view_weight[0][i], p.view_weight[1][i], p.view_weight[2][i]);
    }

    output[index] = float4(srgb_encode(rgb.r), srgb_encode(rgb.g), srgb_encode(rgb.b), 1.0);
}

struct NegativeParams {
    uint width;
    uint height;
    uint layers;
    float crosstalk[9];
    // Density of the film base and orange mask, per channel.
    float base_density[3];
    // The lowest of `base_density`. Bare base in that channel shows as
    // white, so nothing clips.
    float clearest_base;
};

// The negative as it looks on a light table, or to a camera scanning it:
// each channel is the light that gets through the dyes (or silver), the
// base and the mask.
kernel void negative(
    device const float *density [[buffer(0)]],
    device float4 *output [[buffer(1)]],
    constant NegativeParams &p [[buffer(2)]],
    uint2 gid [[thread_position_in_grid]])
{
    if (gid.x >= p.width || gid.y >= p.height) {
        return;
    }
    uint index = gid.y * p.width + gid.x;
    uint plane = p.width * p.height;

    float3 dye;
    if (p.layers == 1) {
        dye = float3(density[index]);
    } else {
        dye = float3(density[index], density[plane + index], density[2 * plane + index]);
    }
    float3 scanned = float3(
        dot(float3(p.crosstalk[0], p.crosstalk[1], p.crosstalk[2]), dye),
        dot(float3(p.crosstalk[3], p.crosstalk[4], p.crosstalk[5]), dye),
        dot(float3(p.crosstalk[6], p.crosstalk[7], p.crosstalk[8]), dye));
    float3 base = float3(p.base_density[0], p.base_density[1], p.base_density[2]);
    float3 transmitted = pow(10.0, -(scanned + base - p.clearest_base));

    output[index] = float4(
        srgb_encode(transmitted.r), srgb_encode(transmitted.g), srgb_encode(transmitted.b), 1.0);
}
