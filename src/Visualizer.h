#pragma once
#include <QColor>
#include <QObject>
#include <QQuickItem>
#include <QQmlEngine>
#include <QSet>
#include <QTimer>
#include "Spectrum.h"
#include <atomic>
#include <chrono>
#include <map>
#include <mutex>
#include <thread>
#include <vector>

struct pa_threaded_mainloop;
struct pa_context;
struct pa_stream;

class Visualizer : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(bool running READ running NOTIFY runningChanged)
    Q_PROPERTY(QList<qreal> bars READ bars NOTIFY barsChanged)

public:
    static constexpr int BarCount = Spectrum::Bars;
    static constexpr int Rate = Spectrum::Rate, Window = Spectrum::Window;

    explicit Visualizer(QObject *parent);
    static Visualizer *create(QQmlEngine *, QJSEngine *);
    ~Visualizer() override;

    bool running() const { return m_running; }
    Q_INVOKABLE void hold(QObject *who, bool on);
    QList<qreal> bars() const { return m_bars; }
    // indexing Visualizer.bars from js copies the whole list every time
    Q_INVOKABLE QList<qreal> levels(int n, bool peak = false) const
    {
        const auto b = Spectrum::buckets(m_bars, n, peak);
        return {b.begin(), b.end()};
    }

signals:
    void runningChanged();
    void barsChanged();

private:
    struct Tap {
        pa_stream *stream = nullptr;
        std::vector<float> ring = std::vector<float>(Window);
        size_t pos = 0;
        std::chrono::steady_clock::time_point last;
        bool ready = false;
    };
    void start();
    void stop();
    void tick();
    void rescan();
    void tap(uint32_t sinkInput);
    void untap(uint32_t sinkInput, bool failed);
    void capture();
    std::thread m_capture;
    std::atomic<bool> m_stopCapture = false;

    static Visualizer *s_instance;
    pa_threaded_mainloop *m_loop = nullptr;
    pa_context *m_ctx = nullptr;
    std::mutex m_lock;
    std::map<uint32_t, Tap> m_taps;
    QTimer m_timer;
    QList<qreal> m_bars;
    bool m_running = false;
    QSet<QObject *> m_users;
};

// one node, a Rectangle per bar was too slow at 60 fps
class SpectrumBars : public QQuickItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QList<qreal> levels MEMBER m_levels NOTIFY changed)
    Q_PROPERTY(int count MEMBER m_count NOTIFY changed)
    Q_PROPERTY(QColor topColor MEMBER m_top NOTIFY changed)
    Q_PROPERTY(QColor bottomColor MEMBER m_bottom NOTIFY changed)
    Q_PROPERTY(bool mirrored MEMBER m_mirrored NOTIFY changed)

public:
    explicit SpectrumBars(QQuickItem *parent = nullptr);

signals:
    void changed();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &now, const QRectF &old) override;

private:
    QList<qreal> m_levels;
    int m_count = 48;
    QColor m_top, m_bottom;
    bool m_mirrored = false;
};
