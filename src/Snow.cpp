#include "Snow.h"
#include <algorithm>
#include <QRandomGenerator>
#include <QSGGeometryNode>
#include <QSGVertexColorMaterial>
#include <cmath>

// numbers from KoiArt, y counts up in the simulation and is flipped to draw

namespace {
constexpr float Pi = 3.14159265f;
constexpr float Gravity = 2500, AirDrag = 0.8f, PuffDrag = 3.2f, Exposure = 0.018f;
constexpr int MaxGrains = 3000, MaxPuffs = 1500, Segments = 10;
// mouse disc a bit below and right of the hotspot of a 24px Breeze arrow
constexpr float Scoop = 6, Wake = 32, ArrowX = 4, ArrowY = 7;
constexpr float Packed = 0.7f;

float rnd(float lo, float hi) { return lo + float(QRandomGenerator::global()->generateDouble()) * (hi - lo); }
float smoothstep(float a, float b, float x)
{
    const float t = std::clamp((x - a) / (b - a), 0.f, 1.f);
    return t * t * (3 - 2 * t);
}
float windDrift(double t)
{
    return float(-142.857 * std::cos(t * 0.07) - 31.579 * std::cos(t * 0.19 + 1.7) - 6.977 * std::cos(t * 0.43 + 4.1));
}
float breezeSpeed(double t)
{
    return float(10 * std::sin(t * 0.07) + 6 * std::sin(t * 0.19 + 1.7) + 3 * std::sin(t * 0.43 + 4.1));
}
float hash(float x, float y)
{
    x = x * 123.34f - std::floor(x * 123.34f), y = y * 456.21f - std::floor(y * 456.21f);
    const float d = x * (x + 45.32f) + y * (y + 45.32f);
    x += d, y += d;
    const float p = x * y;
    return p - std::floor(p);
}

struct Rgb { float r, g, b; };
Rgb mix(Rgb a, Rgb b, float t) { return {a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t}; }

struct Mesh
{
    std::vector<QSGGeometry::ColoredPoint2D> v;
    std::vector<quint32> i;
    quint32 put(float x, float y, Rgb c, float a)
    {
        a = std::clamp(a, 0.f, 1.f);
        QSGGeometry::ColoredPoint2D p;
        p.set(x, y, uchar(c.r * a * 255), uchar(c.g * a * 255), uchar(c.b * a * 255), uchar(a * 255));
        v.push_back(p);
        return quint32(v.size() - 1);
    }
    void tri(quint32 a, quint32 b, quint32 c) { i.insert(i.end(), {a, b, c}); }
    void quad(quint32 a, quint32 b, quint32 c, quint32 d) { tri(a, b, c), tri(b, d, c); }

    void drift(const float *d, const float *base, int n, float x0, float h)
    {
        const Rgb lit{0.925f, 0.94f, 0.965f}, shadow{0.72f, 0.78f, 0.88f}, fresh{0.975f, 0.982f, 0.995f};
        const quint32 first = quint32(v.size());
        for (int i = 0; i < n; i++) {
            const float x = x0 + (i + 0.5f) * 2, bottom = base ? base[i] : 0;
            auto top = [&](int k) { return d[k] + (base ? base[k] : 0); };
            const float slope = (top(std::min(i + 1, n - 1)) - top(std::max(i - 1, 0))) * 0.25f;
            const float light = (slope * 0.447f + 0.894f) / std::sqrt(slope * slope + 1);
            const float cover = std::min(1.f, d[i] * 2);
            const float depths[4] = {0, 0, std::min(2.f, d[i]), d[i]};
            for (int r = 0; r < 4; r++) {
                const float z = depths[r];
                const float shade = (1 - std::exp(-z / 30)) * 0.32f + (1 - light) * 0.6f * std::exp(-z / 5);
                const Rgb c = mix(mix(lit, shadow, std::clamp(shade, 0.f, 1.f)), fresh, std::exp(-z * 0.9f) * 0.6f);
                put(x, h - bottom - d[i] + z - (r == 0), c, r == 0 ? 0 : cover);
            }
        }
        for (int i = 0; i + 1 < n; i++)
            for (quint32 row = 0; row < 3; row++) {
                const quint32 a = first + i * 4 + row, b = a + 4;
                quad(a, b, a + 1, b + 1);
            }
    }

    void dot(float x, float y, float vx, float vy, float size, float alpha, float soft, float lump)
    {
        static float cs[Segments], sn[Segments], ang[Segments];
        if (!cs[0])
            for (int s = 0; s < Segments; s++)
                ang[s] = s * 2 * Pi / Segments, cs[s] = std::cos(ang[s]), sn[s] = std::sin(ang[s]);
        const float tx = vx * Exposure, ty = vy * Exposure, travel = std::hypot(tx, ty);
        const float smear = std::min(travel, size * (lump > 0 ? 1.2f : 2.2f));
        const bool streak = smear > 0.25f;
        const float wx = streak ? tx / travel * smear : 0, wy = streak ? ty / travel * smear : 0;
        alpha *= std::min(size / 2, 1.f) * size / std::max(size + smear * 0.6f, 0.001f);
        if (alpha < 0.002f)
            return;
        const float cx = x - wx / 2, cy = y - wy / 2, radius = size / 2;
        const float core = 0.6f * (1 - soft), rings[3] = {core, (core + 1) / 2, 1};
        const Rgb white{0.965f, 0.975f, 0.995f}, rim{0.62f, 0.67f, 0.77f};
        const quint32 centre = put(cx, cy, white, alpha * (streak ? 0.45f : 1));
        for (int r = 0; r < 3; r++)
            for (int s = 0; s < Segments; s++) {
                float reach = radius * rings[r];
                if (lump > 0)
                    reach *= 1 + 0.14f * std::sin(3 * ang[s] + lump * 40) + 0.08f * std::sin(5 * ang[s] + lump * 21);
                const float side = cs[s] * wx + sn[s] * wy >= 0 ? 1 : -1;
                float shade = smoothstep(0.35f, 1, rings[r]) * 0.65f;
                if (lump > 0)
                    shade += std::clamp((cs[s] * 0.45f + sn[s] * 0.6f) * rings[r], 0.f, 1.f) * 0.4f;
                const float head = streak ? (side > 0 ? 1 : 0.15f) : 1;
                put(cx + cs[s] * reach + side * wx / 2, cy + sn[s] * reach + side * wy / 2, mix(white, rim, std::min(shade, 1.f)),
                    alpha * head * (1 - smoothstep(core, 1, rings[r])));
            }
        for (quint32 s = 0; s < Segments; s++) {
            const quint32 s1 = (s + 1) % Segments, ring = centre + 1;
            tri(centre, ring + s, ring + s1);
            for (quint32 r = 0; r < 2; r++)
                quad(ring + r * Segments + s, ring + r * Segments + s1, ring + (r + 1) * Segments + s, ring + (r + 1) * Segments + s1);
        }
    }
};
}

void SnowGround::deposit(float area, float x, bool roll)
{
    const int n = int(heights.size());
    if (!(area > 0) || n == 0)
        return;
    int c = index(x);
    for (int j = 0; roll && j < 60; j++) {
        const float here = heights[c];
        const float left = c > 0 ? heights[c - 1] : 1e9f, right = c < n - 1 ? heights[c + 1] : 1e9f;
        if (left < here - 1 && left <= right)
            c--;
        else if (right < here - 1)
            c++;
        else
            break;
    }
    const int spread = std::clamp(int(std::sqrt(area / 2)), 2, 24);
    const float total = float((spread + 1) * (spread + 1));
    for (int i = -spread; i <= spread; i++)
        if (c + i >= 0 && c + i < n)
            heights[c + i] += area * float(spread + 1 - std::abs(i)) / total / Column;
}

void SnowGround::relax(float dt)
{
    const int last = int(heights.size()) - 1;
    if (last < 3)
        return;
    float *h = heights.data();
    for (int pass = 0; pass < 6; pass++) {
        bool moved = false;
        for (int k = 0; k < last; k++) {
            const int i = pass % 2 ? last - 1 - k : k;
            const float d = h[i] - h[i + 1];
            if (d > Steepest) {
                const float m = std::min({(d - Steepest) / 2, h[i], room(i + 1)});
                h[i] -= m, h[i + 1] += m, moved |= m > 0.001f;
            } else if (d < -Steepest) {
                const float m = std::min({(-d - Steepest) / 2, h[i + 1], room(i)});
                h[i + 1] -= m, h[i] += m, moved |= m > 0.001f;
            }
        }
        if (!moved)
            break;
    }
    const float creep = std::min(0.25f, dt * 0.6f), round = std::min(0.3f, dt * 6);
    auto move = [&](int k, float m) {
        m = m > 0 ? std::min({m, h[k], room(k + 1)}) : -std::min({-m, h[k + 1], room(k)});
        h[k] -= m, h[k + 1] += m;
    };
    for (int k = 0; k < last; k++)
        move(k, (h[k] - h[k + 1]) * creep);
    for (int k = 1; k < last - 1; k++) {
        const float bump = h[k] - h[k + 1] - (h[k - 1] - h[k] + (h[k + 1] - h[k + 2])) / 2;
        if (std::abs(bump) > 0.02f)
            move(k, bump * round);
    }
}

float SnowGround::room(int i) const
{
    if (holeR <= 0)
        return 1e9f;
    const float dx = (i + 0.5f) * Column - holeX;
    if (std::abs(dx) >= holeR)
        return 1e9f;
    return std::max(0.f, holeY - std::sqrt(holeR * holeR - dx * dx) - heights[i]);
}

void SnowGround::thaw(float dt)
{
    const float floor = capacity * 0.2f;
    for (float &h : heights)
        h -= std::min(h, (0.034f + std::max(0.f, h - floor) / 17.65f) * dt);
}

Snow::Snow(QQuickItem *parent) : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    m_now = rnd(0, 1000);
}

void Snow::setDepth(qreal d)
{
    if (qFuzzyCompare(float(d), m_ground.capacity))
        return;
    m_ground.capacity = float(d);
    if (d <= 0)
        std::fill(m_ground.heights.begin(), m_ground.heights.end(), 0.f);
    emit changed();
}

void Snow::setLevels(const QList<qreal> &levels)
{
    const float h = float(height());
    const float dt = std::clamp(float(m_now - m_levelsAt), 1 / 120.f, 1 / 30.f);
    const bool same = size_t(levels.size()) == m_barTop.size();
    m_barTop.resize(levels.size());
    m_barRise.assign(levels.size(), 0);
    for (qsizetype i = 0; i < levels.size(); i++) {
        const float top = std::max(2.f, float(levels[i]) * h);
        if (same)
            m_barRise[i] = (top - m_barTop[i]) / dt;
        m_barTop[i] = top;
    }
    m_levels = levels;
    m_levelsAt = m_now;
    emit changed();
}

void Snow::geometryChange(const QRectF &now, const QRectF &old)
{
    QQuickItem::geometryChange(now, old);
    m_ground.resize(float(now.width()));
}

Snow::Flake Snow::make(float top) const
{
    const bool big = rnd(0, 1) < 0.02f;
    const float n = big ? 1 : std::pow(rnd(0, 1), 1.6f);
    Flake f;
    f.born = m_now;
    f.x = rnd(-30, float(width()) + 30);
    f.top = top;
    f.fall = (big ? rnd(75, 100) : 16 + n * 50 + rnd(0, 10)) * (m_calm ? 0.6f : 1);
    f.drift = 0.35f + 0.65f * n;
    f.windAtBirth = m_wind;
    f.phase = rnd(0, 2 * Pi);
    f.swayRate = rnd(0.5f, 1.4f);
    f.sway = (big ? rnd(10, 20) : rnd(4, 9) + n * 10) * (m_calm ? 0.5f : 1);
    f.size = big ? rnd(8, 13) : 1.4f + n * 4.4f + rnd(0, 1);
    f.alpha = big ? 0.28f : 0.4f + n * 0.5f;
    f.soft = big ? 0.95f : 0.75f - n * 0.45f;
    f.settles = !big;
    return f;
}

QPointF Snow::position(const Flake &f) const
{
    const float age = float(m_now - f.born), ph = f.phase + f.swayRate * age;
    const float y = f.top - f.fall * (age + 0.12f / (1.3f * f.swayRate) * (std::cos(1.3f * f.phase) - std::cos(1.3f * ph)));
    const float swayed = f.sway / f.swayRate * (std::sin(ph) - std::sin(f.phase) + 0.3f / 2.3f * (std::sin(2.3f * ph) - std::sin(2.3f * f.phase)));
    const float span = float(width()) + 60;
    float x = f.x + f.drift * (m_wind - f.windAtBirth) + swayed;
    x -= span * std::floor((x + 30) / span);
    return {x, y};
}

void Snow::step(float dt)
{
    m_now += dt;
    m_wind = windDrift(m_now);
    m_breeze = breezeSpeed(m_now);
    obstruct();
    fall();
    advanceGrains(dt);
    advancePuffs(dt);
    advanceLoose(dt);
    if (m_ground.capacity > 0) {
        m_ground.thaw(dt);
        m_ground.relax(dt);
    }
}

void Snow::fall()
{
    const float w = float(width()), h = float(height());
    const int want = int(475 * m_amount * w * h / 1e6);
    if (m_flakes.empty())
        while (int(m_flakes.size()) < want)
            m_flakes.push_back(make(h + rnd(0, h * 0.8f)));
    const bool ground = m_ground.capacity > 0;
    for (int i = int(m_flakes.size()) - 1; i >= 0; i--) {
        Flake &f = m_flakes[i];
        const QPointF p = position(f);
        const bool landed = ground && f.settles && p.x() >= 0 && p.x() < w && p.y() <= m_ground.at(p.x());
        if (landed) {
            const float room = std::max(0.f, 1 - m_ground.at(p.x()) / m_ground.capacity);
            m_ground.deposit(f.size * f.size * 1.1f * room, p.x());
        }
        if (!landed && p.y() >= -2 * f.size)
            continue;
        if (int(m_flakes.size()) > want) {
            f = m_flakes.back();
            m_flakes.pop_back();
        } else {
            f = make(h + rnd(0, 40));
        }
    }
    for (int i = 0; i < 20 && int(m_flakes.size()) < want; i++)
        m_flakes.push_back(make(h + rnd(0, h * 0.3f)));
}

void Snow::sweep(float dt)
{
    const QPointF last = m_lastCursor;
    m_lastCursor = m_cursor;
    const float w = float(width()), h = float(height());
    // only over the snow, below the item is the player bar
    const bool inside = m_cursor.x() >= 0 && m_cursor.x() < w && m_cursor.y() >= 0 && m_cursor.y() < h;
    const bool was = inside && last.x() > -1e5 && dt > 0 && m_ground.holeR > 0;
    m_ground.holeR = 0;
    m_cursorVx = m_cursorVy = 0;
    if (!inside)
        return;
    const float cx = float(m_cursor.x()) + ArrowX, cy = h - float(m_cursor.y()) - ArrowY;
    const float lx = was ? m_ground.holeX : cx, ly = was ? m_ground.holeY : cy;
    const float vx = was ? (cx - lx) / dt : 0, vy = was ? (cy - ly) / dt : 0, speed = std::hypot(vx, vy);

    if (m_ground.capacity > 0) {
        const float way = speed < 20 ? 0 : std::abs(vx) > std::abs(vy) * 0.5f ? (vx > 0 ? 1 : -1) : 0;
        const float throwShare = std::clamp((speed - 150) / 700, 0.f, 0.45f);
        const int n = std::max(1, int(std::ceil(std::hypot(cx - lx, cy - ly) / (Scoop * 0.5f))));
        float flung = 0, over = 0;
        for (int k = 1; k <= n; k++) {
            const float px = lx + (cx - lx) * k / n, py = ly + (cy - ly) * k / n;
            const float taken = scoop(px, py);
            if (taken <= 0)
                continue;
            flung += taken * throwShare;
            const float rest = taken * (1 - throwShare) * Packed;
            // cap only the packed snow, the drift ahead keeps its height
            auto pack = [&](float area, float side) {
                const float top = std::max(0.f, py + Scoop * 0.5f), near = px + side * Scoop, far = px + side * (Scoop + 24);
                const int a = m_ground.index(std::min(near, far)), b = m_ground.index(std::max(near, far));
                const std::vector<float> before(m_ground.heights.begin() + a, m_ground.heights.begin() + b + 1);
                m_ground.deposit(area, px + side * (Scoop + 3), false);
                float spill = 0;
                for (int i = a; i <= b; i++) {
                    const float cap = std::max(top, before[i - a]);
                    if (m_ground.heights[i] > cap)
                        spill += (m_ground.heights[i] - cap) * SnowGround::Column, m_ground.heights[i] = cap;
                }
                return spill;
            };
            if (way == 0) {
                m_ground.deposit(pack(rest / 2, -1), px - Scoop - 14, false);
                m_ground.deposit(pack(rest / 2, 1), px + Scoop + 14, false);
            } else {
                const float spill = pack(rest * 0.3f, way) + rest * 0.7f;
                m_ground.deposit(spill * 0.5f, px - way * (Scoop + 2), false);
                over += spill * 0.5f;
            }
        }
        const float fast = std::min(speed, 800.f);
        if (flung >= 14 && fast > 300)
            throwLump(flung, cx, cy + Scoop * 0.5f, vx * 0.35f, 60 + fast * 0.15f);
        else if (flung > 0)
            release(flung, cx, cy + Scoop * 0.5f, vx * 0.35f, 60 + fast * 0.15f, Scoop, 3, 0.6f);
        if (over > 0) {
            const float way = vx > 0 ? 1 : -1;
            release(over, cx + way * Scoop * 0.4f, cy + Scoop + 2, vx * 0.4f, 30 + std::min(speed, 600.f) * 0.08f, 2, 1, 0.4f);
        }
    }
    m_ground.holeX = cx, m_ground.holeY = cy, m_ground.holeR = Scoop;
    m_cursorVx = vx, m_cursorVy = vy;

    if (speed < 20)
        return;
    for (Flake &f : m_flakes) {
        const QPointF p = position(f);
        const float d2 = float((p.x() - cx) * (p.x() - cx) + (p.y() - cy) * (p.y() - cy));
        if (d2 < Wake * Wake) {
            const float push = (1 - std::sqrt(d2) / Wake) * 0.8f * dt;
            f.x += vx * push, f.top += vy * push;
        }
    }
    for (Loose &f : m_loose) {
        const float d2 = (f.x - cx) * (f.x - cx) + (f.y - cy) * (f.y - cy);
        if (d2 < Wake * Wake / 4) {
            const float push = (1 - std::sqrt(d2) / (Wake / 2)) * 0.5f;
            f.vx += vx * push, f.vy += vy * push;
        }
    }
}

float Snow::scoop(float cx, float cy)
{
    float taken = 0;
    for (int i = m_ground.index(cx - Scoop); i <= m_ground.index(cx + Scoop); i++) {
        const float dx = (i + 0.5f) * SnowGround::Column - cx;
        if (std::abs(dx) >= Scoop)
            continue;
        const float keep = std::max(0.f, cy - std::sqrt(Scoop * Scoop - dx * dx));
        float &col = m_ground.heights[i];
        if (col > keep)
            taken += (col - keep) * SnowGround::Column, col = keep;
    }
    return taken;
}

void Snow::obstruct()
{
    if (m_ground.holeR <= 0)
        return;
    const float cx = m_ground.holeX, cy = m_ground.holeY;
    for (Flake &f : m_flakes) {
        const QPointF p = position(f);
        const float r = Scoop + f.size / 2, dx = float(p.x()) - cx, dy = float(p.y()) - cy;
        if (dx * dx + dy * dy < r * r)
            f.x += (dx < 0 ? -1 : 1) * std::sqrt(r * r - dy * dy) - dx;
    }
    auto collide = [&](float &x, float &y, float &vx, float &vy, float size) {
        const float r = Scoop + size / 2, dx = x - cx, dy = y - cy, d = std::hypot(dx, dy);
        if (d >= r || d < 1e-3f)
            return;
        const float nx = dx / d, ny = dy / d, into = (vx - m_cursorVx) * nx + (vy - m_cursorVy) * ny;
        x = cx + nx * r, y = cy + ny * r;
        if (into < 0)
            vx -= (dy > 0 ? 1 : 1.3f) * into * nx, vy -= (dy > 0 ? 1 : 1.3f) * into * ny;
    };
    for (Grain &g : m_grains)
        collide(g.x, g.y, g.vx, g.vy, g.size);
    for (Loose &f : m_loose)
        collide(f.x, f.y, f.vx, f.vy, f.size);
}

void Snow::advanceGrains(float dt)
{
    const float drag = std::exp(-dt * AirDrag), w = float(width());
    const bool ground = m_ground.capacity > 0;
    for (int i = int(m_grains.size()) - 1; i >= 0; i--) {
        Grain &g = m_grains[i];
        g.vy -= Gravity * dt;
        g.vx *= drag, g.vy *= drag;
        g.x += g.vx * dt, g.y += g.vy * dt;
        const bool out = g.x < -30 || g.x > w + 30 || g.y < -20;
        const bool landed = !out && g.vy <= 0 && g.y <= (ground ? m_ground.at(g.x) : 0);
        if (landed && ground)
            land(g);
        if (landed || out) {
            g = m_grains.back();
            m_grains.pop_back();
        }
    }
}

void Snow::land(const Grain &g)
{
    if (g.lump <= 0)
        return m_ground.deposit(g.area, g.x);
    const float speed = std::max(0.f, -g.vy), force = std::clamp(speed / 900, 0.35f, 1.3f);
    const float crumbs = g.area * 0.18f;
    for (float at : {-0.3f, 0.f, 0.3f})
        m_ground.deposit((g.area - crumbs) / 3, g.x + at * g.size);
    const float surface = m_ground.at(g.x);
    release(crumbs, g.x, surface + 1, g.vx * 0.3f, speed * rnd(0.08f, 0.16f), g.size * 0.4f, 1, 0.6f);
    const int puffs = std::min(MaxPuffs - int(m_puffs.size()), int(2 + g.size * 0.6f * force));
    for (int j = 0; j < puffs; j++) {
        const float a = rnd(0.15f, Pi - 0.15f), s = rnd(25, 110) * force;
        m_puffs.push_back({g.x + rnd(-0.5f, 0.5f) * g.size, surface + rnd(0, g.size * 0.4f), std::cos(a) * s * 1.4f + g.vx * 0.2f,
                           std::sin(a) * s * 0.6f, rnd(0.3f, 0.6f) * g.size + 1, rnd(0.1f, 0.22f), rnd(0.45f, 0.9f), 0});
    }
}

void Snow::release(float area, float x, float y, float vx, float vy, float spreadX, float spreadY, float scatter)
{
    if (!(area > 0.05f))
        return;
    const int room = MaxGrains - int(m_grains.size());
    if (room <= 0)
        return m_ground.deposit(area, x);
    const int count = std::min(room, std::clamp(int(area / 3), 1, 6));
    float weights[6], total = 0;
    for (int i = 0; i < count; i++)
        total += weights[i] = rnd(0.2f, 1);
    for (int i = 0; i < count; i++) {
        const float a = area * weights[i] / total;
        m_grains.push_back({x + rnd(-1, 1) * spreadX, y + rnd(0, 1) * spreadY, vx * (1 + rnd(-scatter, scatter)) + rnd(-12, 12),
                            vy * (1 + rnd(-scatter, scatter)) + rnd(-10, 8), a, std::clamp(std::sqrt(a) * 1.05f, 1.1f, 5.f), 0});
    }
}

void Snow::throwLump(float area, float x, float y, float vx, float vy)
{
    if (area < 6)
        return release(area, x, y, vx, vy, 2, 2, 0.25f);
    const int n = int(area / 90) + 1;
    for (int i = 0; i < n; i++) {
        const float a = area / n;
        if (int(m_grains.size()) >= MaxGrains) {
            m_ground.deposit(a, x);
            continue;
        }
        m_grains.push_back({x + rnd(-2, 2), y + rnd(-1, 1), vx * (1 + rnd(-0.2f, 0.2f)) + rnd(-25, 25),
                            vy * (1 + rnd(-0.2f, 0.2f)) + rnd(-80, 0), a, std::min(11.f, std::sqrt(a) * 1.05f), rnd(0.05f, 1)});
    }
}

void Snow::advancePuffs(float dt)
{
    const float drag = std::exp(-dt * PuffDrag);
    for (int i = int(m_puffs.size()) - 1; i >= 0; i--) {
        Puff &p = m_puffs[i];
        p.vx *= drag, p.vy *= drag;
        p.x += (p.vx + m_breeze * 0.4f) * dt, p.y += p.vy * dt;
        if ((p.age += dt) >= p.life) {
            p = m_puffs.back();
            m_puffs.pop_back();
        }
    }
}

float Snow::bedAt(float x, float *rising) const
{
    *rising = 0;
    const int n = int(m_barTop.size());
    if (n == 0)
        return 2;
    const float sp = float(m_spacing), bar = (float(width()) - (n - 1) * sp) / n;
    const int i = std::clamp(int(x / (bar + sp)), 0, n - 1);
    if (m_now - m_levelsAt < 0.06)
        *rising = m_barRise[i];
    return m_barTop[i];
}

void Snow::advanceLoose(float dt)
{
    const float w = float(width()), h = float(height());
    while (int(m_loose.size()) < m_looseCount) {
        const float n = rnd(0, 1);
        m_loose.push_back({rnd(0, w), rnd(0, h), 0, 0, rnd(0, 2 * Pi), rnd(0.5f, 1.4f), (rnd(4, 9) + n * 6) * (m_calm ? 0.5f : 1),
                           (25 + n * 30) * (m_calm ? 0.6f : 1), 0.35f + 0.65f * n, 1.6f + n * 2.4f, 0.55f + n * 0.4f, 0.6f - n * 0.3f});
    }
    if (int(m_loose.size()) > m_looseCount)
        m_loose.resize(std::max(0, m_looseCount));
    const float pull = 1 - std::exp(-dt * PuffDrag);
    const float fastest = PuffDrag * h * 1.2f + 40;
    for (Loose &f : m_loose) {
        f.phase += f.swayRate * dt;
        const float tx = m_breeze * f.drift * 0.3f + f.sway * (std::cos(f.phase) + 0.3f * std::cos(2.3f * f.phase));
        const float ty = -f.fall * (1 + 0.12f * std::sin(1.3f * f.phase));
        f.vx += (tx - f.vx) * pull, f.vy += (ty - f.vy) * pull;
        f.x += f.vx * dt, f.y += f.vy * dt;
        const float r = f.size / 2;
        if (f.x < r)
            f.x = r, f.vx = std::abs(f.vx) * 0.4f;
        else if (f.x > w - r)
            f.x = w - r, f.vx = -std::abs(f.vx) * 0.4f;
        float rising;
        const float bed = bedAt(f.x, &rising) + r;
        if (f.y < bed) {
            f.y = bed;
            if (rising > 30 && f.vy < rising) {
                f.vy = std::min(rising * rnd(0.7f, 1.3f), fastest);
                f.vx += rnd(-0.4f, 0.4f) * f.vy;
            } else if (f.vy < 0) {
                f.vy = 0;
            }
        }
    }
}

QSGNode *Snow::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *node = static_cast<QSGGeometryNode *>(old);
    if (!node) {
        node = new QSGGeometryNode;
        auto *g = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), 0, 0, QSGGeometry::UnsignedIntType);
        g->setDrawingMode(QSGGeometry::DrawTriangles);
        g->setVertexDataPattern(QSGGeometry::StreamPattern);
        g->setIndexDataPattern(QSGGeometry::StreamPattern);
        node->setGeometry(g);
        node->setFlag(QSGNode::OwnsGeometry);
        node->setMaterial(new QSGVertexColorMaterial);
        node->setFlag(QSGNode::OwnsMaterial);
        m_clock.start();
    }
    // cap the step after a hidden window, ORANG_SNOW_STEP fixes it for recording
    static const float fixedStep = qEnvironmentVariable("ORANG_SNOW_STEP").toFloat();
    const float dt = fixedStep > 0 ? fixedStep : std::min(m_clock.restart() / 1000.f, 0.1f);
    const int steps = std::max(1, int(std::ceil(dt / 0.017f)));
    sweep(dt);
    for (int i = 0; i < steps; i++)
        step(dt / steps);

    static Mesh mesh; // render thread only, kept to reuse the memory
    mesh.v.clear(), mesh.i.clear();
    const float h = float(height());

    const auto &col = m_ground.heights;
    const int n = m_ground.capacity > 0 ? int(col.size()) : 0;
    if (n >= 2) {
        mesh.drift(col.data(), nullptr, n, 0, h);
        for (int i = 0; i < n; i++) {
            const float seed = hash(float(i), 31.7f);
            if (seed < 0.985f || col[i] < 2)
                continue;
            const float glint = std::pow(std::max(0.f, std::sin(float(m_now) * (0.6f + seed * 1.8f) + seed * 90)), 28.f);
            if (glint > 0.02f)
                mesh.dot((i + 0.5f) * SnowGround::Column, h - col[i] + 1 + hash(seed, 7.f) * std::min(col[i] - 1, 4.f), 0, 0, 2.2f, glint, 0.2f, 0);
        }
    }
    for (const Flake &f : m_flakes) {
        const QPointF p = position(f);
        if (p.y() > h + f.size * 2)
            continue;
        const float age = float(m_now - f.born), ph = f.phase + f.swayRate * age;
        const float vx = f.drift * m_breeze + f.sway * (std::cos(ph) + 0.3f * std::cos(2.3f * ph));
        const float vy = f.fall * (1 + 0.12f * std::sin(1.3f * ph));
        mesh.dot(float(p.x()), h - float(p.y()), vx, vy, f.size, f.alpha, f.soft, 0);
    }
    for (const Loose &f : m_loose)
        mesh.dot(f.x, h - f.y, f.vx, -f.vy, f.size, f.alpha, f.soft, 0);
    for (const Grain &g : m_grains)
        mesh.dot(g.x, h - g.y, g.vx, -g.vy, g.size, 0.95f, g.lump > 0 ? 0.25f : 0.5f, g.lump);
    for (const Puff &p : m_puffs)
        mesh.dot(p.x, h - p.y, 0, 0, p.size, p.alpha * (1 - p.age / p.life), 1, 0);

    QSGGeometry *g = node->geometry();
    g->allocate(int(mesh.v.size()), int(mesh.i.size()));
    std::copy(mesh.v.begin(), mesh.v.end(), g->vertexDataAsColoredPoint2D());
    std::copy(mesh.i.begin(), mesh.i.end(), g->indexDataAsUInt());
    node->markDirty(QSGNode::DirtyGeometry);
    update();
    return node;
}
