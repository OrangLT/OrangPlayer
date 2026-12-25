#include "Player.h"
#include "Library.h"
#include "Search.h"
#include "Spotify.h"
#include <QClipboard>
#include <QCryptographicHash>
#include <QDir>
#include <QGuiApplication>
#include <QFileInfo>
#include <QProcess>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkAccessManager>
#include <QNetworkInformation>
#include <QNetworkReply>
#include <QRandomGenerator>
#include <QRegularExpression>
#include <QSaveFile>
#include <QSettings>
#include <QStandardPaths>
#include <QUrlQuery>
#include <algorithm>

Player *Player::s_instance = nullptr;

static const QString tempoFilter = QStringLiteral("@orangtempo:rubberband=engine=finer:pitch=quality");
static const QString silenceFilter = QStringLiteral("@orangsilence:lavfi=[silencedetect=n=-50dB:d=0.5]");

static QString cacheDir()
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/audio";
}

static QString cacheFile(const QVariantMap &t)
{
    return cacheDir() + '/' + QCryptographicHash::hash(Tracks::key(t).toUtf8(), QCryptographicHash::Sha1).toHex();
}

static QString videoId(const QVariantMap &t)
{
    const QString src = t.value("source").toString();
    if (src == "youtube" || src == "ytmusic")
        return t.value("id").toString();
    return src == "spotify" ? t.value("match").toString() : QString();
}

static QString sessionFile()
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer/session.json";
}

Player *Player::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Player::Player(QObject *parent)
    : QObject(parent), m_net(new QNetworkAccessManager(this))
{
    s_instance = this;
    connect(this, &Player::trackChanged, this, &Player::autoplay);
    // spotify logs in after the last queue is restored, check again then
    QTimer::singleShot(0, this, [this] { connect(Spotify::instance(), &Spotify::statusChanged, this, &Player::autoplay); });
    m_mpv = mpv_create();
    auto opt = [this](const char *k, const QString &v) { mpv_set_option_string(m_mpv, k, v.toUtf8().constData()); };
    opt("vo", "libmpv");
    opt("hwdec", "auto-safe");
    opt("terminal", "no");
    opt("idle", "yes");
    opt("input-default-bindings", "no");
    opt("input-vo-keyboard", "no");
    opt("audio-display", "no");
    opt("audio-client-name", "orangplayer");
    opt("ytdl-format", "bestvideo[height<=?1080]+bestaudio/best");
    opt("sub-auto", "fuzzy");
    opt("gapless-audio", "weak");
    opt("prefetch-playlist", "yes");
    opt("config", "yes");
    opt("config-dir", QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/orangplayer");
    opt("script-opts", "ytdl_hook-ytdl_path=" + Tracks::ytdlp());
    // youtube links answer 403 for a few seconds after yt-dlp gets them
    opt("stream-lavf-o", "reconnect_on_http_error=403,reconnect_delay_max=10");
    opt("demuxer-max-bytes", "32MiB"); // mpv default is 150+50 MiB, this still fits a song and ~1 min of video
    opt("demuxer-max-back-bytes", "16MiB");
    mpv_request_log_messages(m_mpv, qEnvironmentVariableIsSet("ORANG_MPV_LOG") ? qgetenv("ORANG_MPV_LOG").constData() : "warn");
    if (mpv_initialize(m_mpv) < 0)
        qFatal("mpv failed to start");

    m_active = m_mpv;
    observe(m_mpv);

    connect(this, &Player::queueChanged, this, &Player::preloadNext);
    connect(this, &Player::repeatChanged, this, &Player::preloadNext);
    if (QNetworkInformation::loadBackendByFeatures(QNetworkInformation::Feature::Reachability))
        connect(QNetworkInformation::instance(), &QNetworkInformation::reachabilityChanged, this, &Player::preloadNext);

    m_fadeTimer = new QTimer(this);
    m_fadeTimer->setInterval(40);
    connect(m_fadeTimer, &QTimer::timeout, this, &Player::fadeStep);

    const QDateTime stale = QDateTime::currentDateTime().addMonths(-5);
    for (const QFileInfo &f : QDir(cacheDir()).entryInfoList(QDir::Files))
        if (f.lastModified() < stale)
            QFile::remove(f.filePath());

    restoreSession();
    m_saveTimer.setSingleShot(true);
    m_saveTimer.setInterval(2000);
    connect(&m_saveTimer, &QTimer::timeout, this, &Player::saveSession);
    for (auto sig : {&Player::queueChanged, &Player::trackChanged, &Player::shuffleChanged, &Player::repeatChanged, &Player::pausedChanged})
        connect(this, sig, &m_saveTimer, qOverload<>(&QTimer::start));
    connect(qApp, &QCoreApplication::aboutToQuit, this, &Player::saveSession);
}

void Player::saveSession()
{
    m_saveTimer.stop();
    QDir().mkpath(QFileInfo(sessionFile()).path());
    QSaveFile f(sessionFile());
    if (!f.open(QIODevice::WriteOnly))
        return;
    f.write(QJsonDocument::fromVariant(QVariantMap{
        {"queue", m_queue}, {"unshuffled", m_unshuffled}, {"index", m_index}, {"origin", m_origin},
        {"position", m_idle ? m_resumeAt : m_position}, {"shuffle", m_shuffle}, {"repeat", m_repeat}}).toJson(QJsonDocument::Compact));
    f.commit();
}

void Player::restoreSession()
{
    QFile f(sessionFile());
    if (!f.open(QIODevice::ReadOnly))
        return;
    const QVariantMap s = QJsonDocument::fromJson(f.readAll()).toVariant().toMap();
    m_queue = s.value("queue").toList();
    m_unshuffled = s.value("unshuffled").toList();
    m_origin = s.value("origin").toString();
    m_shuffle = s.value("shuffle").toBool();
    m_repeat = s.value("repeat", m_repeat).toString();
    if (m_queue.isEmpty())
        return;
    m_index = std::clamp(s.value("index").toInt(), 0, int(m_queue.size()) - 1);
    m_resumeAt = m_position = s.value("position").toDouble();
    m_duration = track().value("duration").toDouble();
    m_paused = true;
    int flag = 1;
    mpv_set_property(m_mpv, "pause", MPV_FORMAT_FLAG, &flag);
}

Player::~Player()
{
    for (mpv_handle *h : {m_mpv, m_aux}) {
        if (h) {
            mpv_set_wakeup_callback(h, nullptr, nullptr);
            mpv_terminate_destroy(h);
        }
    }
    s_instance = nullptr;
}

void Player::observe(mpv_handle *h)
{
    const std::pair<const char *, mpv_format> props[] = {
        {"time-pos", MPV_FORMAT_DOUBLE}, {"duration", MPV_FORMAT_DOUBLE}, {"pause", MPV_FORMAT_FLAG},
        {"idle-active", MPV_FORMAT_FLAG}, {"paused-for-cache", MPV_FORMAT_FLAG}, {"seeking", MPV_FORMAT_FLAG},
        {"volume", MPV_FORMAT_DOUBLE}, {"mute", MPV_FORMAT_FLAG}, {"speed", MPV_FORMAT_DOUBLE},
        {"vo-configured", MPV_FORMAT_FLAG}, {"track-list", MPV_FORMAT_NODE}, {"metadata", MPV_FORMAT_NODE},
        {"media-title", MPV_FORMAT_STRING}, {"af-metadata/orangsilence", MPV_FORMAT_NODE},
    };
    for (const auto &[name, fmt] : props)
        mpv_observe_property(h, 0, name, fmt);
    mpv_set_wakeup_callback(h, [](void *ctx) {
        QMetaObject::invokeMethod(static_cast<Player *>(ctx), &Player::handleEvents, Qt::QueuedConnection);
    }, this);
}

mpv_handle *Player::spare()
{
    if (m_active != m_mpv)
        return m_mpv;
    if (!m_aux) {
        m_aux = mpv_create();
        auto opt = [this](const char *k, const QString &v) { mpv_set_option_string(m_aux, k, v.toUtf8().constData()); };
        opt("vo", "null");
        opt("vid", "no");
        opt("terminal", "no");
        opt("idle", "yes");
        opt("audio-display", "no");
        opt("audio-client-name", "orangplayer");
        opt("ytdl-format", "bestaudio/best");
        opt("config", "yes");
        opt("config-dir", QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/orangplayer");
        opt("script-opts", "ytdl_hook-ytdl_path=" + Tracks::ytdlp());
        opt("stream-lavf-o", "reconnect_on_http_error=403,reconnect_delay_max=10");
        opt("demuxer-max-bytes", "32MiB"); // mpv default is 150+50 MiB, this still fits a song and ~1 min of video
        opt("demuxer-max-back-bytes", "16MiB");
        mpv_request_log_messages(m_aux, "error");
        if (mpv_initialize(m_aux) < 0) {
            mpv_terminate_destroy(m_aux);
            m_aux = nullptr;
            return nullptr;
        }
        observe(m_aux);
    }
    return m_aux;
}

void Player::syncSettings(mpv_handle *h)
{
    double volume = m_volume, speed = played();
    int mute = m_muted, pause = m_paused;
    mpv_set_property(h, "volume", MPV_FORMAT_DOUBLE, &volume);
    mpv_set_property(h, "speed", MPV_FORMAT_DOUBLE, &speed);
    mpv_set_property(h, "mute", MPV_FORMAT_FLAG, &mute);
    mpv_set_property(h, "pause", MPV_FORMAT_FLAG, &pause);
    if (m_speed < 1)
        command(h, {"af", "add", tempoFilter});
    if (!m_af.isEmpty())
        command(h, {"af", "add", m_af});
    if (m_trimSilence)
        command(h, {"af", "add", silenceFilter});
}

void Player::setTrimSilence(bool on)
{
    if (on == m_trimSilence)
        return;
    m_trimSilence = on;
    emit trimSilenceChanged();
    for (mpv_handle *h : {m_mpv, m_aux})
        if (h)
            command(h, on ? QStringList{"af", "add", silenceFilter} : QStringList{"af", "remove", "@orangsilence"});
    if (!on && m_skip != 1) {
        m_skip = 1;
        double speed = played();
        mpv_set_property_async(m_active, 0, "speed", MPV_FORMAT_DOUBLE, &speed);
    }
}

// played fast, not cut, so the clock and lyrics stay right
void Player::silence(const QVariantMap &meta)
{
    // mpv keeps old keys, so the last silence_end stays during a new silence
    const double start = meta.value("lavfi.silence_start").toDouble();
    const bool silent = meta.contains("lavfi.silence_start")
                        && (!meta.contains("lavfi.silence_end") || start > meta.value("lavfi.silence_end").toDouble());
    const bool ending = m_duration > 60 && start > m_duration - 30;
    if (silent && ending && m_trimSilence && !m_shared && m_crossfade > 0) {
        maybeCrossfade(true);
        if (m_fading)
            return;
    }
    const double skip = silent && (start < 1 || ending) && m_trimSilence && !m_shared ? 10 : 1;
    if (skip == m_skip)
        return;
    m_skip = skip;
    double speed = played();
    mpv_set_property_async(m_active, 0, "speed", MPV_FORMAT_DOUBLE, &speed);
}

void Player::setAudioEffects(const QVariantList &eq, double balance, double width)
{
    static const int bands[] = {31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000};
    QStringList entries, graph;
    bool flat = true;
    for (int i = 0; i < 10 && i < eq.size(); ++i) {
        const double g = std::clamp(eq[i].toDouble(), -20.0, 20.0);
        flat &= std::abs(g) < 0.05;
        entries << QString("entry(%1,%2)").arg(bands[i]).arg(g, 0, 'f', 1);
    }
    if (!flat)
        graph << "firequalizer=gain_entry='" + entries.join(';') + "'";
    if (std::abs(balance) >= 0.01)
        graph << QString("stereotools=balance_out=%1").arg(std::clamp(balance, -1.0, 1.0), 0, 'f', 2);
    width = std::clamp(width, 0.0, 3.0);
    if (std::abs(width - 1) >= 0.01)
        graph << QString("extrastereo=m=%1").arg(width, 0, 'f', 2);
    // labelled, so "af add" swaps it in place and keeps the user af
    const QString af = graph.isEmpty() ? QString() : "@orang:lavfi=[" + graph.join(',') + "]";
    if (Spotify::instance())
        Spotify::instance()->setEffects(eq, balance, width);
    if (af == m_af)
        return;
    m_af = af;
    for (mpv_handle *h : {m_mpv, m_aux})
        if (h)
            command(h, af.isEmpty() ? QStringList{"af", "remove", "@orang"} : QStringList{"af", "add", af});
}

void Player::setVideoAdjust(const QString &name, int value)
{
    if (QStringList{"brightness", "contrast", "saturation", "hue"}.contains(name))
        mpv_set_property_string(m_mpv, name.toUtf8().constData(), QByteArray::number(std::clamp(value, -100, 100)).constData());
}

void Player::setCrossfade(double seconds)
{
    seconds = std::clamp(seconds, 0.0, 12.0);
    if (seconds == m_crossfade)
        return;
    m_crossfade = seconds;
    emit crossfadeChanged();
}

int Player::nextIndex() const
{
    if (m_index < 0 || m_index >= m_queue.size())
        return -1;
    return m_repeat == "one" ? m_index : m_index + 1 < m_queue.size() ? m_index + 1 : m_repeat == "all" ? 0 : -1;
}

bool Player::fadeable(const QVariantMap &t) const
{
    const QString url = this->url(t);
    if (url.isEmpty() || playsRemote(t))
        return false;
    return m_audioOnly || Tracks::audioSource(t) || (!url.contains("://") && Tracks::isAudioFile(url));
}

void Player::maybeCrossfade(bool now)
{
    const double end = m_trimSilence && m_audibleEnd > 0 ? m_audibleEnd : m_duration;
    if (m_crossfade <= 0 || m_fading || m_noFade || m_duration < m_crossfade * 3 || (!now && m_position < end - m_crossfade))
        return;
    m_noFade = true;
    const int next = nextIndex();
    const QVariantMap t = resolve(next);
    if (next < 0 || m_hasVideo || !fadeable(track()) || !fadeable(t))
        return;
    mpv_handle *in = spare();
    if (!in)
        return;
    command(m_active, {"playlist-clear"});
    m_fadeOut = m_active;
    m_active = in;
    syncSettings(in);
    double silent = 0;
    mpv_set_property(in, "volume", MPV_FORMAT_DOUBLE, &silent);
    command(in, {"loadfile", url(t), "replace", "-1", (fileOptions(t) << "vid=no" << "ytdl-format=bestaudio/best" << "pause=no").join(',')});
    m_fading = true;
    m_fadeClock.invalidate();
    m_preloaded = -1;
    m_preloadedUrl.clear();
    emit finished(track());
    m_index = next;
    startedFile(t);
    emit trackChanged();
    m_fadeTimer->start();
}

void Player::fadeStep()
{
    if (!m_fading)
        return;
    const double p = m_fadeClock.isValid() ? std::min(1.0, m_fadeClock.elapsed() / (m_crossfade * 1000)) : 0.0;
    double in = m_volume * p, out = m_volume * (1 - p);
    mpv_set_property_async(m_active, 0, "volume", MPV_FORMAT_DOUBLE, &in);
    mpv_set_property_async(m_fadeOut, 0, "volume", MPV_FORMAT_DOUBLE, &out);
    if (p >= 1)
        endFade();
}

void Player::endFade()
{
    if (!m_fading)
        return;
    m_fading = false;
    m_fadeTimer->stop();
    command(m_fadeOut, {"stop"});
    syncSettings(m_fadeOut);
    m_fadeOut = nullptr;
    double v = m_volume;
    mpv_set_property_async(m_active, 0, "volume", MPV_FORMAT_DOUBLE, &v);
}

void Player::command(mpv_handle *h, const QStringList &args)
{
    QList<QByteArray> utf8;
    for (const auto &a : args)
        utf8 << a.toUtf8();
    QList<const char *> argv;
    for (const auto &b : utf8)
        argv << b.constData();
    argv << nullptr;
    mpv_command_async(h, 0, argv.data());
}

QVariantList Player::expand(const QStringList &items) const
{
    QVariantList out;
    for (const QString &i : items)
        out += Tracks::open(i);
    return out;
}

void Player::copyText(const QString &text) const
{
    QGuiApplication::clipboard()->setText(text);
}

bool Player::canVideo() const
{
    const QString src = track().value("source").toString();
    return m_stream == "youtube" || ((src == "local" || src == "url") && m_fileHasVideo);
}

void Player::setPaused(bool p)
{
    if (!p && m_idle && !m_remote && !m_buffering && m_index >= 0) {
        int flag = 0;
        mpv_set_property(m_mpv, "pause", MPV_FORMAT_FLAG, &flag);
        load(m_resumeAt);
        return;
    }
    if (m_remote) {
        Spotify::instance()->setPaused(p);
        m_paused = p;
        emit pausedChanged();
        return;
    }
    int flag = p;
    mpv_set_property_async(m_active, 0, "pause", MPV_FORMAT_FLAG, &flag);
    if (m_fading)
        mpv_set_property_async(m_fadeOut, 0, "pause", MPV_FORMAT_FLAG, &flag);
}

void Player::setVolume(double v)
{
    v = std::clamp(v, 0.0, 100.0);
    if (m_fading) {
        m_volume = v;
        emit volumeChanged();
        return;
    }
    mpv_set_property_async(m_active, 0, "volume", MPV_FORMAT_DOUBLE, &v);
}

void Player::setMuted(bool m)
{
    int flag = m;
    for (mpv_handle *h : {m_mpv, m_aux})
        if (h)
            mpv_set_property_async(h, 0, "mute", MPV_FORMAT_FLAG, &flag);
}

void Player::setSpeed(double s)
{
    s = std::clamp(s, 0.25, 4.0);
    // scaletempo2 stutters when slowed, swap only across 1x or it clicks
    const bool slowed = s < 1;
    if (slowed != (m_speed < 1))
        for (mpv_handle *h : {m_mpv, m_aux})
            if (h)
                command(h, slowed ? QStringList{"af", "add", tempoFilter} : QStringList{"af", "remove", "@orangtempo"});
    if (s != m_speed) {
        m_speed = s;
        emit speedChanged();
    }
    double speed = played();
    for (mpv_handle *h : {m_mpv, m_aux})
        if (h)
            mpv_set_property_async(h, 0, "speed", MPV_FORMAT_DOUBLE, &speed);
    if (m_remote && !qFuzzyCompare(s, 1.0))
        load(m_position, true);
}

void Player::setRate(double rate)
{
    rate = std::clamp(rate, 0.5, 2.0);
    if (rate == m_rate)
        return;
    m_rate = rate;
    double speed = played();
    mpv_set_property_async(m_active, 0, "speed", MPV_FORMAT_DOUBLE, &speed);
}

void Player::setShared(bool shared)
{
    if (shared == m_shared)
        return;
    m_shared = shared;
    if (!shared)
        setRate(1);
    // everyone in a room plays the same file, so move to the youtube match
    if (shared && m_remote)
        load(m_position, m_paused);
}

void Player::adoptQueue(const QVariantList &tracks)
{
    if (tracks.isEmpty())
        return;
    if (m_index < 0 || Tracks::key(track()) != Tracks::key(tracks[0].toMap())) {
        playTracks(tracks, 0, {}, 0);
        return;
    }
    QVariantMap current = track();
    if (const QString match = tracks[0].toMap().value("match").toString(); !match.isEmpty() && !current.contains("match"))
        current["match"] = match;
    m_queue = QVariantList{current} + tracks.mid(1);
    m_unshuffled.clear();
    m_index = 0;
    if (m_shuffle) {
        m_shuffle = false;
        emit shuffleChanged();
    }
    m_preloaded = -1;
    m_preloadedUrl.clear();
    emit queueChanged();
    emit trackChanged();
}

void Player::setAudioOnly(bool a)
{
    if (a == m_audioOnly)
        return;
    m_audioOnly = a;
    emit audioOnlyChanged();
    if (m_idle || m_index < 0 || m_remote)
        return;
    if (m_active == m_mpv && (a || m_fileHasVideo))
        mpv_set_property_string(m_mpv, "vid", a ? "no" : "auto");
    else if (!a && canVideo() && url(track()) != Tracks::playable(track()))
        addVideo(track());
    else if (!a && canVideo())
        load(m_position, true);
    m_preloaded = -1;
    preloadNext();
}

void Player::setShuffle(bool s)
{
    if (s == m_shuffle)
        return;
    m_shuffle = s;
    emit shuffleChanged();
    if (m_queue.isEmpty())
        return;
    const QVariant current = m_index >= 0 ? m_queue[m_index] : QVariant();
    if (s) {
        m_unshuffled = m_queue;
        shuffleAfterCurrent();
    } else if (!m_unshuffled.isEmpty()) {
        m_queue = m_unshuffled;
        m_unshuffled.clear();
        m_index = current.isValid() ? m_queue.indexOf(current) : -1;
    }
    emit queueChanged();
    emit trackChanged();
}

void Player::setRepeat(const QString &r)
{
    if (r == m_repeat)
        return;
    m_repeat = r;
    emit repeatChanged();
}

void Player::setQueue(const QVariantList &q)
{
    m_queue = q;
    m_unshuffled.clear();
    emit queueChanged();
}

void Player::playTracks(const QVariantList &tracks, int start, const QString &origin, int shuffle)
{
    if (tracks.isEmpty())
        return;
    m_origin = origin;
    if (shuffle >= 0 && bool(shuffle) != m_shuffle) {
        m_shuffle = shuffle;
        emit shuffleChanged();
    }
    setQueue(tracks);
    m_index = std::clamp(start, 0, int(m_queue.size()) - 1);
    if (m_shuffle) {
        m_unshuffled = tracks;
        m_queue.move(m_index, 0);
        m_index = 0;
        shuffleAfterCurrent();
        emit queueChanged();
    }
    playAt(m_index);
}

void Player::shuffleAfterCurrent()
{
    auto *rng = QRandomGenerator::global();
    for (qsizetype i = m_queue.size() - 1; i > m_index + 1; --i)
        m_queue.swapItemsAt(i, m_index + 1 + rng->bounded(int(i - m_index)));
}

void Player::playAt(int i)
{
    if (i < 0 || i >= m_queue.size())
        return;
    m_index = i;
    emit trackChanged();
    load();
}

void Player::enqueue(const QVariantMap &t)
{
    m_queue << t;
    if (!m_unshuffled.isEmpty())
        m_unshuffled << t;
    emit queueChanged();
    if (m_idle && m_queue.size() == 1)
        playAt(0);
}

void Player::playNext(const QVariantMap &t)
{
    m_queue.insert(m_index + 1, t);
    if (!m_unshuffled.isEmpty())
        m_unshuffled << t;
    emit queueChanged();
    if (m_idle && m_index < 0)
        playAt(0);
}

void Player::removeAt(int i)
{
    if (i < 0 || i >= m_queue.size())
        return;
    m_unshuffled.removeOne(m_queue[i]);
    m_queue.removeAt(i);
    emit queueChanged();
    if (i < m_index) {
        --m_index;
        emit trackChanged();
    } else if (i == m_index) {
        if (m_index < m_queue.size())
            playAt(m_index);
        else
            stop();
    }
}

void Player::move(int from, int to)
{
    if (from < 0 || to < 0 || from >= m_queue.size() || to >= m_queue.size() || from == to)
        return;
    m_queue.move(from, to);
    if (m_index == from)
        m_index = to;
    else if (from < m_index && to >= m_index)
        --m_index;
    else if (from > m_index && to <= m_index)
        ++m_index;
    emit queueChanged();
    emit trackChanged();
}

void Player::clearQueue()
{
    const QVariant current = m_index >= 0 ? m_queue.value(m_index) : QVariant();
    setQueue(current.isValid() ? QVariantList{current} : QVariantList());
    m_index = current.isValid() ? 0 : -1;
    emit trackChanged();
}

void Player::next()
{
    if (m_index + 1 < m_queue.size())
        playAt(m_index + 1);
    else if (m_repeat == "all" && !m_queue.isEmpty())
        playAt(0);
}

// repeated failures mean youtube is blocking us, skipping makes it worse
void Player::skipAfterError()
{
    // in a room skipping would skip for everyone, wait for the retry
    if (m_shared)
        return;
    if (++m_errorsInARow < std::min(3, int(m_queue.size()))) {
        advance();
        return;
    }
    m_errorsInARow = 0;
    int flag = 1;
    mpv_set_property(m_active, "pause", MPV_FORMAT_FLAG, &flag);
}

void Player::previous()
{
    if (m_position > 3 || m_index <= 0)
        seek(0);
    else
        playAt(m_index - 1);
}

void Player::advance()
{
    if (m_repeat == "one")
        load();
    else if (m_index + 1 < m_queue.size() || m_repeat == "all")
        next();
}

void Player::autoplay()
{
    // in a room radio would add different songs on each side
    if (m_shared || m_index < 0 || m_index != m_queue.size() - 1 || m_repeat != "off")
        return;
    const QString radio = QSettings().value("ui/radio", "ytmusic").toString();
    const bool spotify = radio == "spotify";
    if (radio == "off" || (spotify && !(Spotify::instance() && Spotify::instance()->loggedIn())))
        return;
    const QString last = Tracks::key(m_queue.last().toMap());
    if (last == m_autoplayFor)
        return;
    m_autoplayFor = last;
    QVariantList recent = m_queue;
    if (auto *lib = Library::instance())
        recent += lib->recentTracks(100);
    auto add = [this, last](const QVariantList &tracks) {
        if (m_queue.isEmpty() || Tracks::key(m_queue.last().toMap()) != last)
            return;
        const bool ended = m_idle && m_index == m_queue.size() - 1;
        for (const auto &t : tracks.mid(0, 10))
            enqueue(t.toMap());
        if (ended && !tracks.isEmpty())
            playAt(m_index + 1);
        else
            preloadNext();
    };
    if (spotify)
        Spotify::instance()->suggest(m_queue.mid(std::max(0, int(m_queue.size()) - 5)), recent, add);
    else
        Search::instance()->radio(m_queue.last().toMap(), recent, add);
}

void Player::seek(double seconds)
{
    emit seeked();
    seekTo(seconds);
}

void Player::seekTo(double seconds)
{
    endFade();
    if (m_remote) {
        m_position = std::max(0.0, seconds);
        Spotify::instance()->seek(m_position);
        emit positionChanged();
        return;
    }
    if (m_idle) {
        m_resumeAt = m_position = std::max(0.0, seconds);
        emit positionChanged();
        return;
    }
    command({"seek", QString::number(std::max(0.0, seconds)), "absolute"});
}

void Player::stop()
{
    if (m_remote) {
        Spotify::instance()->stop();
        m_remote = false;
        m_idle = true;
        emit idleChanged();
    }
    endFade();
    m_preloaded = -1;
    m_preloadedUrl.clear();
    m_waitingFor.clear();
    m_buffering = false;
    emit bufferingChanged();
    command({"stop"});
}

void Player::remoteEvent(const QString &event, const QString &uri, double position)
{
    const QVariantMap t = track();
    if (!m_remote || uri != "spotify:track:" + t.value("id").toString())
        return;
    if (event == "position" || event == "playing" || event == "paused") {
        m_position = position;
        emit positionChanged();
    }
    if (event == "playing" || event == "paused") {
        if (m_paused != (event == "paused")) {
            m_paused = event == "paused";
            emit pausedChanged();
        }
        if (m_buffering) {
            m_buffering = false;
            emit bufferingChanged();
        }
    } else if (event == "loading") {
        m_buffering = true;
        emit bufferingChanged();
    } else if (event == "end") {
        emit finished(t);
        if (m_repeat != "off" || m_index + 1 < m_queue.size()) {
            advance();
        } else {
            m_remote = false;
            m_idle = true;
            emit idleChanged();
        }
    } else if (event == "unavailable") {
        if (!t.value("remoteRetried").toBool()) {
            updateTrack({{"remoteRetried", true}});
            QTimer::singleShot(3000, this, [this, key = Tracks::key(t)] {
                if (m_remote && Tracks::key(track()) == key)
                    load(m_position, m_paused);
            });
            return;
        }
        emit error(tr("Spotify won't play %1 here, trying the YouTube match").arg(t.value("title").toString()));
        updateTrack({{"remoteFailed", true}});
        load();
    }
}

void Player::videoOutputReady()
{
    if (m_active == m_mpv && !m_idle && m_fileHasVideo && !m_hasVideo && !m_audioOnly) {
        mpv_set_property_string(m_mpv, "vid", "no");
        mpv_set_property_string(m_mpv, "vid", "auto");
    }
}

void Player::updateTrack(const QVariantMap &fields)
{
    if (m_index < 0 || m_index >= m_queue.size())
        return;
    QVariantMap t = m_queue[m_index].toMap();
    for (auto it = fields.begin(); it != fields.end(); ++it)
        t[it.key()] = it.value();
    m_queue[m_index] = t;
    emit trackChanged();
    emit queueChanged();
}

QVariantMap Player::resolve(int i)
{
    if (i < 0 || i >= m_queue.size())
        return {};
    QVariantMap q = m_queue[i].toMap();
    if (auto *lib = Library::instance(); lib && q.value("source") == "local" && !q.value("tagged").toBool()) {
        const QVariantMap tags = lib->fileTrack(q.value("path").toString());
        for (auto it = tags.begin(); it != tags.end(); ++it)
            if (!q.contains(it.key()) || q.value(it.key()).toString().isEmpty() || it.key() == "title")
                q[it.key()] = it.value();
        q["tagged"] = true;
        m_queue[i] = q;
        if (i == m_index)
            emit trackChanged();
        emit queueChanged();
    }
    if (auto *lib = Library::instance()) {
        if (const QString copy = lib->localCopy(Tracks::key(q)); !copy.isEmpty() && q.value("localPath") != copy) {
            q["localPath"] = copy;
            m_queue[i] = q;
        }
    }
    return q;
}

bool Player::playsRemote(const QVariantMap &t) const
{
    auto *spotify = Spotify::instance();
    return t.value("source") == "spotify" && !QFileInfo::exists(t.value("localPath").toString()) && spotify
           && spotify->canPlay() && !t.value("remoteFailed").toBool() && qFuzzyCompare(m_speed, 1.0) && !m_shared && !offline();
}

// unknown (no network manager) counts as online
bool Player::offline() const
{
    const auto *net = QNetworkInformation::instance();
    return net && net->reachability() != QNetworkInformation::Reachability::Online
           && net->reachability() != QNetworkInformation::Reachability::Unknown;
}

bool Player::onDisk(const QVariantMap &t) const
{
    const QString u = url(t);
    return !u.isEmpty() && !u.contains("://");
}

void Player::skipOffline()
{
    for (int n = 1; n < m_queue.size(); ++n) {
        int i = m_index + n;
        if (i >= m_queue.size()) {
            if (m_repeat != "all")
                break;
            i -= m_queue.size();
        }
        if (onDisk(resolve(i))) {
            emit error(tr("You're offline, skipped %n song(s) that aren't saved on this computer", nullptr, n));
            playAt(i);
            return;
        }
    }
    stop();
    emit error(tr("You're offline, and nothing left in the queue is saved on this computer"));
}

static QString cachedFormat(const QString &path)
{
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? Tracks::containerFormat(f.read(16)) : QString();
}

QStringList Player::fileOptions(const QVariantMap &t) const
{
    QStringList opts = Tracks::audioSource(t) ? QStringList{"vid=no", "ytdl-format=bestaudio/best"} : QStringList{m_audioOnly ? "vid=no" : "vid=auto"};
    // room files are untrusted, force the container so mpv never reads a playlist
    const QString u = url(t);
    if (u.startsWith(cacheDir() + '/'))
        opts << "demuxer=lavf" << "demuxer-lavf-format=" + cachedFormat(u) << "ordered-chapters=no";
    else if (!u.isEmpty() && u == t.value("relayUrl").toString())
        opts << "ytdl=no" << "demuxer=lavf" << "demuxer-lavf-format=" + t.value("relayFormat").toString() << "ordered-chapters=no";
    return opts;
}

QString Player::cachePath(const QVariantMap &t) const
{
    return cacheFile(t);
}

QString Player::offlineFile(int i)
{
    const QString u = url(resolve(i));
    return u.isEmpty() || u.contains("://") || Tracks::key(m_queue.value(i).toMap()).startsWith("local:") ? QString() : u;
}

QString Player::url(const QVariantMap &t) const
{
    const QString stream = Tracks::playable(t);
    if (!stream.isEmpty() && !stream.startsWith("http"))
        return stream;
    const QString cached = cacheFile(t);
    // a cached file that isnt audio or video never gets to mpv
    if (QFileInfo::exists(cached) && !cachedFormat(cached).isEmpty())
        return cached;
    if (const QString relay = t.value("relayUrl").toString(); !relay.isEmpty())
        return relay;
    return stream;
}

void Player::playFromRelay(const QString &url, const QString &format)
{
    updateTrack({{"relayUrl", url}, {"relayFormat", format}});
    load();
}

static bool needsMatch(const QVariantMap &t)
{
    return t.value("source") == "spotify" && !t.contains("match");
}

void Player::load(double start, bool keepPaused)
{
    const QVariantMap t = resolve(m_index);
    if (offline() && !onDisk(t))
        return skipOffline();
    const bool remote = playsRemote(t);
    const QString url = remote ? QString() : this->url(t);
    const bool matching = !remote && url.isEmpty() && needsMatch(t);
    if (!remote && !matching && url.isEmpty()) {
        emit error(tr("Can't play %1 yet").arg(t.value("title", tr("this track")).toString()));
        return;
    }
    m_resumeAt = 0;
    m_waitingFor.clear();
    m_preloaded = -1;
    m_preloadedUrl.clear();
    endFade();
    if (m_active != m_mpv) {
        command(m_active, {"stop"});
        m_active = m_mpv;
        syncSettings(m_mpv);
    }
    auto *spotify = Spotify::instance();
    // wait before preloading, skipping through songs gets spotify rate limits
    QTimer::singleShot(10000, this, [this, key = Tracks::key(t)] {
        if (m_idle || Tracks::key(track()) != key)
            return;
        if (m_remote)
            Spotify::instance()->cache(track());
        if (const QVariantMap next = resolve(nextIndex()); playsRemote(next)) {
            Spotify::instance()->cache(next);
            Spotify::instance()->preload(next);
        }
    });
    if (remote) {
        if (!m_remote)
            command({"stop"});
        m_remote = true;
        m_stream = "spotify";
        m_segments.clear();
        m_fileHasVideo = false;
        m_position = start;
        m_duration = t.value("duration").toDouble();
        m_idle = false;
        m_buffering = true;
        if (!keepPaused)
            m_paused = false;
        for (auto sig : {&Player::positionChanged, &Player::durationChanged, &Player::idleChanged, &Player::bufferingChanged,
                         &Player::pausedChanged, &Player::hasVideoChanged})
            emit (this->*sig)();
        spotify->setVolume(m_muted ? 0 : m_volume);
        spotify->play(t, start, m_paused);
        cacheAhead();
        return;
    }
    if (m_remote || matching) {
        if (m_remote)
            spotify->stop();
        m_remote = false;
        // mpv pause flag goes stale while spotify plays and survives the reload
        int flag = keepPaused && m_paused;
        mpv_set_property(m_active, "pause", MPV_FORMAT_FLAG, &flag);
        m_paused = flag;
        emit pausedChanged();
    }
    if (matching) {
        command({"stop"});
        m_stream = "youtube";
        emit hasVideoChanged();
        m_waitingFor = Tracks::key(t);
        m_waitStart = start;
        m_buffering = true;
        emit bufferingChanged();
        findMatch(t);
        return;
    }
    QStringList opts = fileOptions(t);
    if (start > 0)
        opts << "start=" + QString::number(start);
    if (!keepPaused)
        opts << "pause=no";
    startedFile(t, start);
    m_buffering = true;
    emit bufferingChanged();
    command({"loadfile", url, "replace", "-1", opts.join(',')});
}

void Player::findMatch(const QVariantMap &t)
{
    const QString key = Tracks::key(t);
    if (m_matching.contains(key))
        return;
    m_matching << key;
    Search::instance()->match(t, this, [this, key, title = t.value("title").toString()](const QString &id) {
        m_matching.removeOne(key);
        for (QVariantList *list : {&m_queue, &m_unshuffled}) {
            for (QVariant &v : *list) {
                QVariantMap q = v.toMap();
                if (Tracks::key(q) == key) {
                    q["match"] = id;
                    v = q;
                }
            }
        }
        emit queueChanged();
        if (key != m_waitingFor || Tracks::key(track()) != key)
            return;
        m_waitingFor.clear();
        if (!id.isEmpty()) {
            load(m_waitStart, true);
            return;
        }
        m_buffering = false;
        emit bufferingChanged();
        emit error(tr("Couldn't find %1 on YouTube").arg(title));
        skipAfterError();
    });
}

void Player::cacheAudio(const QVariantMap &t)
{
    const QString stream = Tracks::playable(t), file = cacheFile(t);
    if (m_caching || offline() || !stream.startsWith("http") || t.value("source") == "url" || QFileInfo::exists(file) || m_uncacheable.contains(file))
        return;
    QDir().mkpath(cacheDir());
    m_caching = new QProcess(this);
    connect(m_caching, &QProcess::finished, this, [this, proc = m_caching.data(), file](int code) {
        proc->deleteLater();
        const QString done = QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
        if (code == 0 && QFileInfo::exists(done))
            QFile::rename(done, file);
        else
            m_uncacheable.insert(file); // live, too big or blocked, once is enough
        preloadNext();
    });
    m_caching->start(Tracks::ytdlp(), {"--no-playlist", "--no-warnings", "--no-mtime", "--embed-metadata", "--match-filter", "!is_live",
                                       "--max-filesize", "100M", "-f", "bestaudio/best", "--print", "after_move:filepath",
                                       "-o", QString(file).replace('%', "%%") + ".%(ext)s", stream});
}

void Player::findSilentEnd(const QVariantMap &t)
{
    m_audibleEnd = 0;
    if (m_silenceScan)
        m_silenceScan->kill();
    const QString file = url(t);
    if (!m_trimSilence || m_crossfade <= 0 || file.isEmpty() || file.contains("://") || !QFileInfo::exists(file))
        return;
    auto *proc = new QProcess(this);
    m_silenceScan = proc;
    proc->setProcessChannelMode(QProcess::MergedChannels);
    connect(proc, &QProcess::finished, this, [this, proc, key = Tracks::key(t)] {
        proc->deleteLater();
        if (proc != m_silenceScan || Tracks::key(track()) != key)
            return;
        const QString out = QString::fromUtf8(proc->readAll());
        const auto length = QRegularExpression(R"(Duration: (\d+):(\d+):([\d.]+))").match(out);
        const double total = length.captured(1).toDouble() * 3600 + length.captured(2).toDouble() * 60 + length.captured(3).toDouble();
        double start = -1, end = -1;
        for (auto it = QRegularExpression(R"(silence_(start|end): ([\d.]+))").globalMatch(out); it.hasNext();) {
            const auto m = it.next();
            (m.captured(1) == "start" ? start : end) = m.captured(2).toDouble();
            if (m.captured(1) == "start")
                end = -1;
        }
        if (start > 0 && total > 0 && (end < 0 || end > total - 0.2))
            m_audibleEnd = start;
    });
    proc->start("ffmpeg", {"-hide_banner", "-nostats", "-sseof", "-40", "-copyts", "-i", file, "-vn",
                           "-af", "silencedetect=n=-50dB:d=0.5", "-f", "null", "-"});
}

void Player::startedFile(const QVariantMap &t, double start)
{
    m_noFade = false;
    findSilentEnd(t);
    if (m_skip != 1) {
        m_skip = 1;
        double speed = played();
        mpv_set_property_async(m_active, 0, "speed", MPV_FORMAT_DOUBLE, &speed);
    }
    m_segments.clear();
    m_fileHasVideo = false;
    m_stream = t.value("source") == "spotify" ? QStringLiteral("youtube") : t.value("source").toString();
    m_position = start;
    m_duration = t.value("duration").toDouble();
    emit positionChanged();
    emit durationChanged();
    emit hasVideoChanged();
    if (QFile cached(cacheFile(t)); cached.exists() && cached.open(QIODevice::ReadWrite))
        cached.setFileTime(QDateTime::currentDateTime(), QFileDevice::FileModificationTime);
    if (const QString id = videoId(t); m_sponsorBlock && !id.isEmpty() && Tracks::playable(t).startsWith("http"))
        fetchSegments(id);
    addVideo(t);
}

void Player::addVideo(const QVariantMap &t)
{
    if (m_videoFetch)
        m_videoFetch->kill();
    const QString stream = Tracks::playable(t);
    if (m_audioOnly || Tracks::audioSource(t) || !stream.startsWith("http") || url(t) == stream)
        return;
    m_videoFetch = new QProcess(this);
    connect(m_videoFetch, &QProcess::finished, this, [this, proc = m_videoFetch.data(), key = Tracks::key(t)](int code) {
        proc->deleteLater();
        const QString video = QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
        if (code == 0 && video.startsWith("http") && !m_audioOnly && !m_remote && Tracks::key(track()) == key) {
            // cached sound keeps its forced container, youtube video is probed as usual
            command({"set", "file-local-options/demuxer", "auto"});
            command({"set", "file-local-options/demuxer-lavf-format", ""});
            command({"video-add", video, "select"});
        }
    });
    m_videoFetch->start(Tracks::ytdlp(), {"--no-playlist", "--no-warnings", "-g", "-f", "bestvideo[height<=?1080]", stream});
}

// one download at a time, librespot cache cant play offline so use youtube
void Player::cacheAhead()
{
    if (m_idle || m_index < 0 || m_index >= m_queue.size() || offline())
        return;
    for (const int i : {nextIndex(), m_index}) {
        if (i < 0)
            continue;
        const QVariantMap t = resolve(i);
        if (onDisk(t))
            continue;
        if (needsMatch(t))
            findMatch(t);
        else
            cacheAudio(t);
    }
}

// gapless needs the next file already in the mpv playlist
void Player::preloadNext()
{
    cacheAhead();
    if (m_remote || m_idle || m_index < 0 || m_index >= m_queue.size())
        return;
    const int next = nextIndex();
    const QVariantMap t = resolve(next);
    const bool remote = next < 0 || playsRemote(t) || (offline() && !onDisk(t));
    const QString url = remote ? QString() : this->url(t);
    if (!remote && url.isEmpty() && needsMatch(t))
        findMatch(t);
    if (next == m_preloaded && url == m_preloadedUrl)
        return;
    command({"playlist-clear"});
    m_preloaded = url.isEmpty() ? -1 : next;
    m_preloadedUrl = url;
    if (!url.isEmpty())
        command({"loadfile", url, "append", "-1", fileOptions(t).join(',')});
}

// sponsorblock by hash prefix, so the server never sees the video
void Player::fetchSegments(const QString &id)
{
    const QByteArray prefix = QCryptographicHash::hash(id.toUtf8(), QCryptographicHash::Sha256).toHex().left(4);
    QUrl url("https://sponsor.ajay.app/api/skipSegments/" + prefix);
    QUrlQuery query;
    query.addQueryItem("categories", R"(["sponsor","selfpromo","interaction","intro","outro","music_offtopic"])");
    url.setQuery(query);
    QNetworkRequest req(url);
    req.setTransferTimeout(8000);
    auto *reply = m_net->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply, id] {
        reply->deleteLater();
        if (videoId(track()) != id)
            return;
        for (const auto &v : QJsonDocument::fromJson(reply->readAll()).array()) {
            const QJsonObject video = v.toObject();
            if (video["videoID"].toString() != id)
                continue;
            for (const auto &s : video["segments"].toArray()) {
                const QJsonObject seg = s.toObject();
                const auto range = seg["segment"].toArray();
                if (seg["actionType"].toString("skip") == "skip" && range.size() == 2)
                    m_segments.append({range[0].toDouble(), range[1].toDouble(), seg["videoDuration"].toDouble(), seg["category"].toString()});
            }
        }
    });
}

static QVariant nodeToVariant(const mpv_node *n)
{
    switch (n->format) {
    case MPV_FORMAT_STRING: return QString::fromUtf8(n->u.string);
    case MPV_FORMAT_FLAG: return bool(n->u.flag);
    case MPV_FORMAT_INT64: return qlonglong(n->u.int64);
    case MPV_FORMAT_DOUBLE: return n->u.double_;
    case MPV_FORMAT_NODE_ARRAY: {
        QVariantList l;
        for (int i = 0; i < n->u.list->num; ++i)
            l << nodeToVariant(&n->u.list->values[i]);
        return l;
    }
    case MPV_FORMAT_NODE_MAP: {
        QVariantMap m;
        for (int i = 0; i < n->u.list->num; ++i)
            m[QString::fromUtf8(n->u.list->keys[i])] = nodeToVariant(&n->u.list->values[i]);
        return m;
    }
    default: return {};
    }
}

void Player::handleProperty(mpv_event_property *p)
{
    const QByteArray name(p->name);
    const bool has = p->format != MPV_FORMAT_NONE;
    auto dbl = [&] { return has ? *static_cast<double *>(p->data) : 0.0; };
    auto flag = [&] { return has && *static_cast<int *>(p->data); };
    if (m_remote && name != "volume" && name != "mute" && name != "speed" && name != "vo-configured")
        return;
    if (m_fading && name == "volume")
        return;

    // these go missing while a file opens, load() already set them
    if (!has && (name == "time-pos" || name == "duration" || name == "paused-for-cache" || name == "seeking"))
        return;
    if (name == "time-pos") {
        m_position = dbl();
        emit positionChanged();
        for (const auto &s : std::as_const(m_segments)) {
            // marked on another cut or covering most of the song, dont skip it
            const bool fits = m_duration > 0 && (s.videoDuration <= 0 || std::abs(s.videoDuration - m_duration) < 3)
                              && s.end - s.start < m_duration / 2;
            if (m_sponsorBlock && fits && m_position >= s.start && m_position < s.end - 0.5) {
                seekTo(s.end);
                emit segmentSkipped(s.category);
                break;
            }
        }
        maybeCrossfade();
    } else if (name == "duration") {
        m_duration = dbl();
        emit durationChanged();
        if (m_duration > 0 && track().value("duration").toDouble() <= 0)
            updateTrack({{"duration", m_duration}});
    } else if (name == "pause") {
        m_paused = flag();
        emit pausedChanged();
    } else if (name == "idle-active") {
        m_idle = flag();
        emit idleChanged();
    } else if (name == "paused-for-cache" || name == "seeking") {
        const bool b = flag();
        if (b != m_buffering) {
            m_buffering = b;
            emit bufferingChanged();
        }
    } else if (name == "volume") {
        m_volume = dbl();
        emit volumeChanged();
        if (m_remote)
            Spotify::instance()->setVolume(m_muted ? 0 : m_volume);
    } else if (name == "mute") {
        m_muted = flag();
        emit mutedChanged();
        if (m_remote)
            Spotify::instance()->setVolume(m_muted ? 0 : m_volume);
    } else if (name == "vo-configured") {
        m_hasVideo = flag();
        emit hasVideoChanged();
    } else if (name == "track-list" && has) {
        bool video = false;
        for (const auto &v : nodeToVariant(static_cast<mpv_node *>(p->data)).toList()) {
            const auto m = v.toMap();
            video |= m["type"] == "video" && !m["albumart"].toBool();
        }
        m_fileHasVideo = video;
        emit hasVideoChanged();
    } else if (name == "metadata" && has) {
        QVariantMap md;
        const auto raw = nodeToVariant(static_cast<mpv_node *>(p->data)).toMap();
        for (auto it = raw.begin(); it != raw.end(); ++it)
            md[it.key().toLower()] = it.value();
        const QVariantMap t = track();
        QVariantMap fill;
        for (const char *k : {"artist", "album", "title"})
            if (md.contains(k) && (t.value(k).toString().isEmpty() || (QLatin1String(k) == "title" && t["source"] == "local")))
                fill[k] = md[k];
        if (!fill.isEmpty())
            updateTrack(fill);
    } else if (name == "af-metadata/orangsilence" && has) {
        silence(nodeToVariant(static_cast<mpv_node *>(p->data)).toMap());
    } else if (name == "media-title" && has) {
        const QString title = QString::fromUtf8(*static_cast<char **>(p->data));
        const QVariantMap t = track();
        if (!title.isEmpty() && (t.value("title").toString().isEmpty() || t.value("titleFromPlayer").toBool()))
            updateTrack({{"title", title}, {"titleFromPlayer", true}});
    }
}

void Player::handleEvents()
{
    static QString lastError;
    for (mpv_handle *h : {m_mpv, m_aux}) {
      while (h) {
        mpv_event *ev = mpv_wait_event(h, 0);
        if (ev->event_id == MPV_EVENT_NONE)
            break;
        if (h != m_active && ev->event_id != MPV_EVENT_LOG_MESSAGE)
            continue;
        switch (ev->event_id) {
        case MPV_EVENT_PROPERTY_CHANGE:
            handleProperty(static_cast<mpv_event_property *>(ev->data));
            break;
        case MPV_EVENT_LOG_MESSAGE: {
            auto *msg = static_cast<mpv_event_log_message *>(ev->data);
            const QString text = QString::fromUtf8(msg->text).trimmed();
            qWarning().noquote() << "[mpv]" << msg->prefix << text;
            // the first error says why (youtube bot check), later ones dont
            if (msg->log_level <= MPV_LOG_LEVEL_ERROR && lastError.isEmpty())
                lastError = text;
            break;
        }
        case MPV_EVENT_PLAYBACK_RESTART:
            if (m_buffering) {
                m_buffering = false;
                emit bufferingChanged();
            }
            // start the fade once the new song plays, streams take a while
            if (m_fading && !m_fadeClock.isValid())
                m_fadeClock.start();
            break;
        case MPV_EVENT_FILE_LOADED:
            m_errorsInARow = 0;
            lastError.clear();
            preloadNext();
            break;
        case MPV_EVENT_END_FILE: {
            if (m_remote)
                break;
            auto *ef = static_cast<mpv_event_end_file *>(ev->data);
            if (ef->reason == MPV_END_FILE_REASON_EOF && m_preloaded >= 0) {
                emit finished(track());
                m_index = m_preloaded;
                m_preloaded = -1;
                m_preloadedUrl.clear();
                startedFile(track());
                emit trackChanged();
            } else if (ef->reason == MPV_END_FILE_REASON_EOF) {
                emit finished(track());
                advance();
            } else if (ef->reason == MPV_END_FILE_REASON_ERROR) {
                m_preloaded = -1;
                m_preloadedUrl.clear();
                m_buffering = false;
                emit bufferingChanged();
                const QString title = track().value("title").toString();
                emit error(tr("Couldn't play %1: %2").arg(title.isEmpty() ? tr("this track") : title,
                                                         lastError.isEmpty() ? QString::fromUtf8(mpv_error_string(ef->error)) : lastError));
                lastError.clear();
                skipAfterError();
            }
            break;
        }
        default:
            break;
        }
      }
    }
}
