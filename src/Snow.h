#pragma once
#include <QElapsedTimer>
#include <QPointF>
#include <QQuickItem>
#include <vector>

struct SnowGround
{
    static constexpr float Column = 2.f;
    // about 50 degrees, sticky snow holds walls before it slumps
    static constexpr float Steepest = 1.25f * Column;
    float capacity = 24;
    std::vector<float> heights;
    float holeX = 0, holeY = 0, holeR = 0;

    void resize(float width) { heights.resize(size_t(std::max(0.f, std::ceil(width / Column)))); }
    int index(float x) const { return std::clamp(int(x / Column), 0, std::max(0, int(heights.size()) - 1)); }
    float at(float x) const { return heights.empty() ? 0 : heights[index(x)]; }
    void deposit(float area, float x, bool roll = true);
    void relax(float dt);
    float room(int i) const;
    void thaw(float dt);
};

class Snow : public QQuickItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(qreal amount MEMBER m_amount NOTIFY changed)
    Q_PROPERTY(bool calm MEMBER m_calm NOTIFY changed)
    Q_PROPERTY(qreal depth READ depth WRITE setDepth NOTIFY changed)
    Q_PROPERTY(QPointF cursor MEMBER m_cursor NOTIFY changed)
    Q_PROPERTY(QList<qreal> levels READ levels WRITE setLevels NOTIFY changed)
    Q_PROPERTY(qreal spacing MEMBER m_spacing NOTIFY changed)
    Q_PROPERTY(int loose MEMBER m_looseCount NOTIFY changed)

public:
    explicit Snow(QQuickItem *parent = nullptr);
    qreal depth() const { return m_ground.capacity; }
    void setDepth(qreal d);
    QList<qreal> levels() const { return m_levels; }
    void setLevels(const QList<qreal> &levels);
    // public for the tests
    void sweep(float dt);
    void step(float dt);
    struct Loose { float x, y, vx, vy, phase, swayRate, sway, fall, drift, size, alpha, soft; };
    const std::vector<Loose> &looseFlakes() const { return m_loose; }
    SnowGround &ground() { return m_ground; }

signals:
    void changed();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &now, const QRectF &old) override;

private:
    struct Flake { double born; float x, top, fall, drift, windAtBirth, phase, swayRate, sway, size, alpha, soft; bool settles; };
    struct Grain { float x, y, vx, vy, area, size, lump; };
    struct Puff { float x, y, vx, vy, size, alpha, life, age; };

    Flake make(float top) const;
    QPointF position(const Flake &f) const;
    void fall();
    void advanceGrains(float dt);
    void advancePuffs(float dt);
    void advanceLoose(float dt);
    float scoop(float cx, float cy);
    void obstruct();
    void land(const Grain &g);
    void release(float area, float x, float y, float vx, float vy, float spreadX, float spreadY, float scatter);
    void throwLump(float area, float x, float y, float vx, float vy);
    float bedAt(float x, float *rising) const;

    std::vector<Flake> m_flakes;
    std::vector<Grain> m_grains;
    std::vector<Puff> m_puffs;
    std::vector<Loose> m_loose;
    SnowGround m_ground;
    QElapsedTimer m_clock;
    double m_now = 0, m_levelsAt = 0;
    float m_wind = 0, m_breeze = 0, m_cursorVx = 0, m_cursorVy = 0;
    qreal m_amount = 1, m_spacing = 3;
    int m_looseCount = 0;
    bool m_calm = false;
    QPointF m_cursor{-1e6, -1e6}, m_lastCursor{-1e6, -1e6};
    QList<qreal> m_levels;
    std::vector<float> m_barTop, m_barRise;
};
