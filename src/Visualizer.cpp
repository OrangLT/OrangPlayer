#include "Visualizer.h"
#include "Player.h"
#include "Spectrum.h"
#include <QSGGeometryNode>
#include <QSGVertexColorMaterial>
#include <chrono>
#ifdef Q_OS_WIN
#include <windows.h>
#include <audioclient.h>
#include <mmdeviceapi.h>
#if __has_include(<audioclientactivationparams.h>)
#include <audioclientactivationparams.h>
#else
// older mingw headers lack the process loopback types
enum AUDIOCLIENT_ACTIVATION_TYPE { AUDIOCLIENT_ACTIVATION_TYPE_DEFAULT, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK };
enum PROCESS_LOOPBACK_MODE { PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE };
struct AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { DWORD TargetProcessId; PROCESS_LOOPBACK_MODE ProcessLoopbackMode; };
struct AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_TYPE ActivationType;
    union { AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS ProcessLoopbackParams; };
};
#endif
#else
#include <pulse/pulseaudio.h>
#include <fstream>
#include <string_view>
#include <unistd.h>
#endif

Visualizer *Visualizer::s_instance = nullptr;

Visualizer *Visualizer::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Visualizer::Visualizer(QObject *parent) : QObject(parent)
{
    s_instance = this;
    m_bars.fill(0, BarCount);
    m_timer.setInterval(16);
    connect(&m_timer, &QTimer::timeout, this, &Visualizer::tick);
}

Visualizer::~Visualizer()
{
    stop();
}

// per holder, so holding twice or dying while holding cant keep it running
void Visualizer::hold(QObject *who, bool on)
{
    if (!who || on == m_users.contains(who))
        return;
    if (on) {
        m_users.insert(who);
        connect(who, &QObject::destroyed, this, [this, who] { hold(who, false); });
    } else {
        m_users.remove(who);
        disconnect(who, nullptr, this, nullptr);
    }
    const bool r = !m_users.isEmpty();
    if (r == m_running)
        return;
    m_running = r;
    emit runningChanged();
    r ? start() : stop();
}

void Visualizer::tick()
{
    using namespace std::chrono;
    std::vector<float> mix(Window);
    bool any = false;
    {
        std::lock_guard g(m_lock);
        const auto now = steady_clock::now();
        for (const auto &[_, t] : m_taps) {
            if (now - t.last > 200ms) // corked or stopped stream, dont freeze its last spectrum
                continue;
            any = true;
            for (int i = 0; i < Window; ++i)
                mix[i] += t.ring[(t.pos + i) % Window];
        }
    }
    // undo the cubic volume gain, near zero that would only blow up noise
    const Player *p = Player::instance();
    const double gain = !p ? 1 : p->muted() ? 0 : std::pow(p->volume() / 100, 3);
    if (gain < 1e-6)
        std::fill(mix.begin(), mix.end(), 0.f);
    if ((!any || gain < 1e-6) && std::all_of(m_bars.begin(), m_bars.end(), [](qreal v) { return v < 0.001; }))
        return;
    const auto target = Spectrum::analyze(mix, std::max(gain, 1e-6));
    for (int b = 0; b < BarCount; ++b)
        m_bars[b] += (target[b] - m_bars[b]) * (target[b] > m_bars[b] ? 0.6 : 0.12);
    emit barsChanged();
}

#ifdef Q_OS_WIN
namespace {
struct Activated : IActivateAudioInterfaceCompletionHandler, IAgileObject {
    HANDLE done = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    LONG refs = 1;
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void **out) override
    {
        if (id == __uuidof(IUnknown) || id == __uuidof(IActivateAudioInterfaceCompletionHandler))
            *out = static_cast<IActivateAudioInterfaceCompletionHandler *>(this);
        else if (id == __uuidof(IAgileObject))
            *out = static_cast<IAgileObject *>(this);
        else
            return *out = nullptr, E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override
    {
        const LONG r = InterlockedDecrement(&refs);
        if (!r) {
            CloseHandle(done);
            delete this;
        }
        return r;
    }
    HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperation *) override { return SetEvent(done), S_OK; }
};

IAudioClient *processLoopback()
{
    using Activate = HRESULT(WINAPI *)(LPCWSTR, REFIID, PROPVARIANT *, IActivateAudioInterfaceCompletionHandler *, IActivateAudioInterfaceAsyncOperation **);
    const auto activate = reinterpret_cast<Activate>(GetProcAddress(LoadLibraryW(L"mmdevapi.dll"), "ActivateAudioInterfaceAsync"));
    if (!activate)
        return nullptr;
    AUDIOCLIENT_ACTIVATION_PARAMS params{};
    params.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    params.ProcessLoopbackParams.TargetProcessId = GetCurrentProcessId();
    params.ProcessLoopbackParams.ProcessLoopbackMode = PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;
    PROPVARIANT v{};
    v.vt = VT_BLOB;
    v.blob.cbSize = sizeof params;
    v.blob.pBlobData = reinterpret_cast<BYTE *>(&params);
    auto *done = new Activated;
    IActivateAudioInterfaceAsyncOperation *op = nullptr;
    IAudioClient *client = nullptr;
    if (SUCCEEDED(activate(L"VAD\\Process_Loopback", __uuidof(IAudioClient), &v, done, &op))) {
        HRESULT hr = E_FAIL;
        IUnknown *unknown = nullptr;
        if (WaitForSingleObject(done->done, 3000) == WAIT_OBJECT_0 && SUCCEEDED(op->GetActivateResult(&hr, &unknown)) && SUCCEEDED(hr) && unknown) {
            unknown->QueryInterface(__uuidof(IAudioClient), reinterpret_cast<void **>(&client));
            unknown->Release();
        }
        op->Release();
    }
    done->Release();
    return client;
}

IAudioClient *speakersLoopback()
{
    IMMDeviceEnumerator *devices = nullptr;
    IMMDevice *device = nullptr;
    IAudioClient *client = nullptr;
    if (SUCCEEDED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, __uuidof(IMMDeviceEnumerator), reinterpret_cast<void **>(&devices)))
        && SUCCEEDED(devices->GetDefaultAudioEndpoint(eRender, eConsole, &device)))
        device->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, reinterpret_cast<void **>(&client));
    if (device)
        device->Release();
    if (devices)
        devices->Release();
    return client;
}
}

void Visualizer::start()
{
    m_stopCapture = false;
    m_capture = std::thread(&Visualizer::capture, this);
    m_timer.start();
}

void Visualizer::stop()
{
    m_timer.stop();
    m_stopCapture = true;
    if (m_capture.joinable())
        m_capture.join();
    {
        std::lock_guard g(m_lock);
        m_taps.clear();
    }
    m_bars.fill(0, BarCount);
    emit barsChanged();
}

void Visualizer::capture()
{
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    WAVEFORMATEX format{WAVE_FORMAT_IEEE_FLOAT, 1, Rate, Rate * sizeof(float), sizeof(float), 32, 0};
    const DWORD flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    HANDLE ready = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    IAudioCaptureClient *capture = nullptr;
    IAudioClient *client = processLoopback();
    if (!client || FAILED(client->Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200000, 0, &format, nullptr))) {
        if (client)
            client->Release();
        client = speakersLoopback();
        if (client && FAILED(client->Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200000, 0, &format, nullptr))) {
            client->Release();
            client = nullptr;
        }
    }
    if (client && SUCCEEDED(client->SetEventHandle(ready))
        && SUCCEEDED(client->GetService(__uuidof(IAudioCaptureClient), reinterpret_cast<void **>(&capture))) && SUCCEEDED(client->Start())) {
        {
            std::lock_guard g(m_lock);
            m_taps[0].ready = true;
        }
        while (!m_stopCapture) {
            if (WaitForSingleObject(ready, 100) != WAIT_OBJECT_0)
                continue;
            BYTE *data = nullptr;
            UINT32 frames = 0;
            DWORD state = 0;
            while (SUCCEEDED(capture->GetBuffer(&data, &frames, &state, nullptr, nullptr)) && frames) {
                std::lock_guard g(m_lock);
                Tap &t = m_taps[0];
                const auto *samples = reinterpret_cast<const float *>(data);
                for (UINT32 i = 0; i < frames; ++i, t.pos = (t.pos + 1) % Window)
                    t.ring[t.pos] = state & AUDCLNT_BUFFERFLAGS_SILENT ? 0.f : samples[i];
                t.last = std::chrono::steady_clock::now();
                capture->ReleaseBuffer(frames);
            }
        }
        client->Stop();
    }
    if (capture)
        capture->Release();
    if (client)
        client->Release();
    CloseHandle(ready);
    CoUninitialize();
}

void Visualizer::rescan() {}
void Visualizer::tap(uint32_t) {}
void Visualizer::untap(uint32_t, bool) {}
#else
static bool ours(int pid)
{
    if (pid == getpid())
        return true;
    std::ifstream f("/proc/" + std::to_string(pid) + "/stat");
    std::string stat((std::istreambuf_iterator<char>(f)), {});
    const auto close = stat.rfind(')');
    int ppid = 0;
    return close != std::string::npos && std::sscanf(stat.c_str() + close + 1, " %*c %d", &ppid) == 1 && ppid == getpid();
}

void Visualizer::start()
{
    m_loop = pa_threaded_mainloop_new();
    m_ctx = pa_context_new(pa_threaded_mainloop_get_api(m_loop), "orangplayer visualizer");
    pa_context_set_state_callback(m_ctx, [](pa_context *c, void *self) {
        if (pa_context_get_state(c) != PA_CONTEXT_READY)
            return;
        pa_context_set_subscribe_callback(c, [](pa_context *, pa_subscription_event_type_t e, uint32_t idx, void *self) {
            auto *v = static_cast<Visualizer *>(self);
            if ((e & PA_SUBSCRIPTION_EVENT_TYPE_MASK) == PA_SUBSCRIPTION_EVENT_REMOVE)
                v->untap(idx, false);
            else
                v->rescan();
        }, self);
        pa_operation_unref(pa_context_subscribe(c, PA_SUBSCRIPTION_MASK_SINK_INPUT, nullptr, nullptr));
        static_cast<Visualizer *>(self)->rescan();
    }, this);
    pa_context_connect(m_ctx, nullptr, PA_CONTEXT_NOFLAGS, nullptr);
    pa_threaded_mainloop_start(m_loop);
    m_timer.start();
}

void Visualizer::stop()
{
    m_timer.stop();
    if (m_loop) {
        pa_threaded_mainloop_lock(m_loop);
        while (!m_taps.empty())
            untap(m_taps.begin()->first, false);
        pa_context_set_state_callback(m_ctx, nullptr, nullptr);
        pa_context_set_subscribe_callback(m_ctx, nullptr, nullptr);
        pa_context_disconnect(m_ctx);
        pa_context_unref(m_ctx);
        pa_threaded_mainloop_unlock(m_loop);
        pa_threaded_mainloop_stop(m_loop);
        pa_threaded_mainloop_free(m_loop);
        m_loop = nullptr;
        m_ctx = nullptr;
    }
    m_bars.fill(0, BarCount);
    emit barsChanged();
}

// everything below runs on the pulse thread

void Visualizer::rescan()
{
    pa_operation_unref(pa_context_get_sink_input_info_list(m_ctx, [](pa_context *, const pa_sink_input_info *i, int eol, void *self) {
        if (eol)
            return;
        // mpv streams via pipewire carry no pid, only the client name
        const char *pid = pa_proplist_gets(i->proplist, PA_PROP_APPLICATION_PROCESS_ID);
        const char *name = pa_proplist_gets(i->proplist, PA_PROP_APPLICATION_NAME);
        if (pid ? ours(std::atoi(pid)) : name && std::string_view(name) == "orangplayer")
            static_cast<Visualizer *>(self)->tap(i->index);
    }, this));
}

void Visualizer::tap(uint32_t sinkInput)
{
    if (m_taps.count(sinkInput))
        return;
    const pa_sample_spec spec{PA_SAMPLE_FLOAT32NE, Rate, 1};
    pa_stream *s = pa_stream_new(m_ctx, "visualizer", &spec, nullptr);
    pa_stream_set_monitor_stream(s, sinkInput);
    {
        std::lock_guard g(m_lock);
        m_taps[sinkInput].stream = s;
    }
    pa_stream_set_read_callback(s, [](pa_stream *s, size_t, void *self) {
        auto *v = static_cast<Visualizer *>(self);
        const void *data;
        size_t bytes;
        while (pa_stream_peek(s, &data, &bytes) == 0 && bytes) {
            if (data) {
                std::lock_guard g(v->m_lock);
                const auto it = v->m_taps.find(pa_stream_get_monitor_stream(s));
                if (it == v->m_taps.end())
                    break;
                Tap &t = it->second;
                for (size_t i = 0; i < bytes / sizeof(float); ++i, t.pos = (t.pos + 1) % Window)
                    t.ring[t.pos] = static_cast<const float *>(data)[i];
                t.last = std::chrono::steady_clock::now();
            }
            pa_stream_drop(s);
        }
    }, this);
    pa_stream_set_state_callback(s, [](pa_stream *s, void *self) {
        auto *v = static_cast<Visualizer *>(self);
        const auto st = pa_stream_get_state(s);
        if (st == PA_STREAM_READY) {
            std::lock_guard g(v->m_lock);
            if (const auto it = v->m_taps.find(pa_stream_get_monitor_stream(s)); it != v->m_taps.end())
                it->second.ready = true;
        } else if (st == PA_STREAM_FAILED || st == PA_STREAM_TERMINATED)
            v->untap(pa_stream_get_monitor_stream(s), true);
    }, this);
    pa_buffer_attr attr{uint32_t(-1), uint32_t(-1), uint32_t(-1), uint32_t(-1), 512 * sizeof(float)};
    pa_stream_connect_record(s, nullptr, &attr, pa_stream_flags_t(PA_STREAM_DONT_MOVE | PA_STREAM_ADJUST_LATENCY));
}

void Visualizer::untap(uint32_t sinkInput, bool failed)
{
    pa_stream *s = nullptr;
    bool wasReady = false;
    {
        std::lock_guard g(m_lock);
        const auto it = m_taps.find(sinkInput);
        if (it == m_taps.end())
            return;
        s = it->second.stream;
        wasReady = it->second.ready;
        m_taps.erase(it);
    }
    pa_stream_set_read_callback(s, nullptr, nullptr);
    pa_stream_set_state_callback(s, nullptr, nullptr);
    if (!failed)
        pa_stream_disconnect(s);
    pa_stream_unref(s);
    // the sink input moved and that kills its monitor, follow it
    if (failed && wasReady)
        rescan();
}
#endif

SpectrumBars::SpectrumBars(QQuickItem *parent) : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    connect(this, &SpectrumBars::changed, this, &QQuickItem::update);
}

void SpectrumBars::geometryChange(const QRectF &now, const QRectF &old)
{
    QQuickItem::geometryChange(now, old);
    update();
}

QSGNode *SpectrumBars::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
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
    }
    constexpr int Arc = 4, Ring = 4 * (Arc + 1), Spacing = 3;
    const int n = std::max(0, m_count);
    const float w = float(width()), h = float(height()), bar = (w - (n - 1) * Spacing) / std::max(1, n);
    QSGGeometry *g = node->geometry();
    g->allocate(n * (1 + 2 * Ring), n * Ring * 9);
    auto *v = g->vertexDataAsColoredPoint2D();
    quint32 *idx = g->indexDataAsUInt();
    const auto put = [&v](float x, float y, const QColor &c, float a) {
        a *= c.alphaF();
        v++->set(x, y, uchar(c.redF() * a * 255), uchar(c.greenF() * a * 255), uchar(c.blueF() * a * 255), uchar(a * 255));
    };
    for (int b = 0; b < n && bar > 0; ++b) {
        const float level = b < m_levels.size() ? float(m_levels[b]) : 0;
        const float bh = std::max(2.f, level * h), x0 = b * (bar + Spacing), y0 = m_mirrored ? (h - bh) / 2 : h - bh;
        const float r = std::min({bar / 2, 3.f, bh / 2});
        const auto colour = [&](float y) {
            const float t = std::clamp((y - y0) / bh, 0.f, 1.f);
            return QColor::fromRgbF(m_top.redF() + (m_bottom.redF() - m_top.redF()) * t, m_top.greenF() + (m_bottom.greenF() - m_top.greenF()) * t,
                                    m_top.blueF() + (m_bottom.blueF() - m_top.blueF()) * t, m_top.alphaF() + (m_bottom.alphaF() - m_top.alphaF()) * t);
        };
        const quint32 first = quint32(b * (1 + 2 * Ring));
        put(x0 + bar / 2, y0 + bh / 2, colour(y0 + bh / 2), 1);
        for (int edge = 0; edge < 2; ++edge) {
            const float grow = edge ? 0.5f : -0.5f;
            const float cx[4] = {x0 + bar - r, x0 + bar - r, x0 + r, x0 + r}, cy[4] = {y0 + r, y0 + bh - r, y0 + bh - r, y0 + r};
            for (int c = 0; c < 4; ++c)
                for (int k = 0; k <= Arc; ++k) {
                    const float a = float(std::numbers::pi) / 2 * (c - 1 + float(k) / Arc);
                    const float px = cx[c] + std::cos(a) * (r + grow), py = cy[c] + std::sin(a) * (r + grow);
                    put(px, py, colour(py), edge ? 0 : 1);
                }
        }
        for (int k = 0; k < Ring; ++k) {
            const quint32 k1 = (k + 1) % Ring, in = first + 1, out = in + Ring;
            *idx++ = first, *idx++ = in + k, *idx++ = in + k1;
            *idx++ = in + k, *idx++ = out + k, *idx++ = in + k1;
            *idx++ = in + k1, *idx++ = out + k, *idx++ = out + k1;
        }
    }
    if (bar <= 0)
        g->allocate(0, 0);
    node->markDirty(QSGNode::DirtyGeometry);
    return node;
}
