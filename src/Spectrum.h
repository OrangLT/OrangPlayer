#pragma once
#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <numbers>
#include <vector>

// header only so the test needs nothing else
namespace Spectrum {
constexpr int Bars = 64, Rate = 48000, Window = 4096;
constexpr float FloorDb = -70, CeilDb = -10;
using Levels = std::array<float, Bars>;

inline void fft(std::vector<std::complex<double>> &a)
{
    const size_t n = a.size();
    for (size_t i = 1, j = 0; i < n; ++i) {
        size_t bit = n >> 1;
        for (; j & bit; bit >>= 1)
            j ^= bit;
        j ^= bit;
        if (i < j)
            std::swap(a[i], a[j]);
    }
    for (size_t len = 2; len <= n; len <<= 1) {
        const double sr = std::cos(-2 * std::numbers::pi / len), si = std::sin(-2 * std::numbers::pi / len);
        // std::complex operator* checks for nan and inf, about twice as slow
        double *d = reinterpret_cast<double *>(a.data());
        for (size_t i = 0; i < n; i += len) {
            double wr = 1, wi = 0;
            for (size_t j = 0; j < len / 2; ++j) {
                double *p = d + 2 * (i + j), *q = d + 2 * (i + j + len / 2);
                const double vr = q[0] * wr - q[1] * wi, vi = q[0] * wi + q[1] * wr;
                q[0] = p[0] - vr, q[1] = p[1] - vi;
                p[0] += vr, p[1] += vi;
                const double t = wr * sr - wi * si;
                wi = wr * si + wi * sr, wr = t;
            }
        }
    }
}

// divided by gain squared so the volume doesnt matter
inline Levels analyze(const std::vector<float> &samples, double gain)
{
    static const auto edges = [] {
        std::array<int, Bars + 1> e;
        for (int b = 0; b <= Bars; ++b) {
            const int bin = std::lround(40 * std::pow(16000.0 / 40, double(b) / Bars) * Window / Rate);
            e[b] = b ? std::max(e[b - 1] + 1, bin) : bin;
        }
        return e;
    }();
    static const auto hann = [] {
        std::array<double, Window> w;
        for (int i = 0; i < Window; ++i)
            w[i] = 0.5 - 0.5 * std::cos(2 * std::numbers::pi * i / (Window - 1));
        return w;
    }();
    std::vector<std::complex<double>> a(Window);
    for (int i = 0; i < Window && i < int(samples.size()); ++i)
        a[i] = samples[i] * hann[i];
    fft(a);
    // a full scale sine through a hann window sums to N*N*3/32, that is 0 dB
    const double norm = double(Window) * Window * 3 / 32 * std::pow(std::max(gain, 1e-6), 2);
    Levels out;
    for (int b = 0; b < Bars; ++b) {
        double p = 0;
        for (int k = edges[b]; k < edges[b + 1]; ++k)
            p += std::norm(a[k]);
        const double db = 10 * std::log10(p / norm + 1e-12);
        out[b] = std::clamp(float((db - FloorDb) / (CeilDb - FloorDb)), 0.f, 1.f);
    }
    return out;
}
template <class Bars_>
std::vector<double> buckets(const Bars_ &bars, int n, bool peak)
{
    const int size = int(bars.size());
    std::vector<double> out(std::max(0, n));
    for (int i = 0; i < n && size; ++i) {
        const int s = std::min(i * size / n, size - 1), e = std::max(s + 1, (i + 1) * size / n);
        double v = 0;
        for (int j = s; j < e; ++j)
            v = peak ? std::max(v, double(bars[j])) : v + bars[j];
        out[i] = peak ? v : v / (e - s);
    }
    return out;
}
}
