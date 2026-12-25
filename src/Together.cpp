#include "Together.h"
#include "Player.h"
#include "Tracks.h"
#include <QCryptographicHash>
#include <QDateTime>
#include <QFile>
#include <QNetworkReply>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <QUrlQuery>
#include <algorithm>

static Together *s_instance = nullptr;

// ORANG_RELAY is for a test relay, the app itself only talks tls
static QString relay()
{
    const QString env = qEnvironmentVariable("ORANG_RELAY");
    return env.startsWith("ws://") || env.startsWith("wss://") ? env : QStringLiteral("wss://player.oranges.lt");
}

static const qint64 MaxFile = 64 * 1024 * 1024;

// the relay only knows a song by this hash, never by its name
static QString fileName(const QVariantMap &t)
{
    return QCryptographicHash::hash(Tracks::key(t).toUtf8(), QCryptographicHash::Sha1).toHex();
}

static double localNow()
{
    return double(QDateTime::currentMSecsSinceEpoch());
}

Together *Together::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Together::Together(QObject *parent) : QObject(parent)
{
    s_instance = this;
    m_ws.setMaxAllowedIncomingMessageSize(256 * 1024);
    m_ws.setMaxAllowedIncomingFrameSize(256 * 1024);
    connect(&m_ws, &QWebSocket::connected, this, [this] {
        m_retries = 0;
        m_clock.clear();
        m_pings = 0;
        ping();
    });
    connect(&m_ws, &QWebSocket::textMessageReceived, this, &Together::received);
    connect(&m_ws, &QWebSocket::disconnected, this, [this] {
        const bool gone = int(m_ws.closeCode()) == 4004;
        const QString room = m_room.isEmpty() ? m_joining : m_room;
        if (room.isEmpty() && !m_connecting)
            return;
        if (!gone && !room.isEmpty() && m_retries++ < 5) {
            QTimer::singleShot(1000 * m_retries, this, [this, room] {
                if (m_room == room || m_joining == room)
                    open(room);
            });
            return;
        }
        emit Player::instance()->error(gone ? tr("That listening room doesn't exist anymore") : tr("Lost the connection to the listening room"));
        leave();
    });

    m_ping.setInterval(15000);
    connect(&m_ping, &QTimer::timeout, this, &Together::ping);
    m_tick.setInterval(250);
    connect(&m_tick, &QTimer::timeout, this, &Together::tick);
    m_publish.setSingleShot(true);
    m_publish.setInterval(120);
    connect(&m_publish, &QTimer::timeout, this, &Together::publish);

    auto *p = Player::instance();
    for (auto sig : {&Player::trackChanged, &Player::queueChanged, &Player::pausedChanged, &Player::speedChanged})
        connect(p, sig, this, [this] { localChange(); });
    connect(p, &Player::seeked, this, [this] { localChange(true); });
    connect(p, &Player::bufferingChanged, this, [this, p] {
        if (!p->buffering() && m_resendWhenPlaying) {
            m_resendWhenPlaying = false;
            localChange(true);
        }
    });
}

void Together::start()
{
    leave();
    open({});
}

bool Together::join(const QString &codeOrLink)
{
    static const QRegularExpression code(R"((?:^|[^A-Za-z0-9_-])([A-Za-z0-9_-]{22})(?:$|[^A-Za-z0-9_-]))");
    const auto m = code.match(codeOrLink.trimmed());
    if (!m.hasMatch())
        return false;
    leave();
    open(m.captured(1));
    return true;
}

void Together::leave()
{
    m_room.clear();
    m_joining.clear();
    m_connecting = false;
    m_members = 0;
    m_hasState = false;
    m_queue.clear();
    m_asked.clear();
    m_offered.clear();
    m_tried.invalidate();
    m_resendWhenPlaying = false;
    m_ping.stop();
    m_tick.stop();
    m_publish.stop();
    m_ws.abort();
    m_rate = 1;
    Player::instance()->setShared(false);
    emit changed();
}

void Together::open(const QString &room)
{
    QUrl url(relay() + "/ws");
    if (!room.isEmpty()) {
        QUrlQuery q;
        q.addQueryItem("room", room);
        url.setQuery(q);
    }
    m_ws.abort();
    m_joining = room;
    m_connecting = true;
    emit changed();
    m_ws.open(url);
}

void Together::ping()
{
    if (m_ws.state() != QAbstractSocket::ConnectedState)
        return;
    m_ws.sendTextMessage(QJsonDocument(QJsonObject{{"t", "ping"}, {"c", localNow()}}).toJson(QJsonDocument::Compact));
    if (++m_pings < 6)
        QTimer::singleShot(300, this, &Together::ping);
    else if (!m_ping.isActive())
        m_ping.start();
}

double Together::serverNow() const
{
    return localNow() + m_offset;
}

double Together::expected() const
{
    return m_paused ? m_pos : m_pos + (serverNow() - m_at) / 1000 * m_speed;
}

void Together::received(const QString &text)
{
    const QVariantMap msg = QJsonDocument::fromJson(text.toUtf8()).object().toVariantMap();
    const QString type = msg.value("t").toString();
    if (type == "pong") {
        // like ntp, the fastest round trip is the truest
        const double now = localNow(), rtt = now - msg.value("c").toDouble();
        if (rtt < 0 || rtt > 10000)
            return;
        m_clock.append({rtt, msg.value("s").toDouble() + rtt / 2 - now});
        if (m_clock.size() > 10)
            m_clock.removeFirst();
        m_offset = std::min_element(m_clock.begin(), m_clock.end())->second;
    } else if (type == "hello") {
        if (m_clock.isEmpty())
            m_offset = msg.value("s").toDouble() - localNow();
        m_room = msg.value("room").toString();
        m_joining.clear();
        m_connecting = false;
        Player::instance()->setShared(true);
        m_tick.start();
        emit changed();
        if (take(msg.value("state").toMap()))
            apply();
        else
            localChange(true);
    } else if (type == "state") {
        if (take(msg.value("state").toMap()))
            apply();
    } else if (type == "need") {
        offer(msg.value("name").toString());
    } else if (type == "file") {
        fetch(msg.value("name").toString(), msg.value("format").toString());
    } else if (type == "members") {
        m_members = std::clamp(msg.value("n").toInt(), 0, 100);
        emit changed();
    }
}

// the state comes from others, check every field and drop anything off
bool Together::take(const QVariantMap &state)
{
    QVariantList queue;
    for (const auto &v : state.value("queue").toList().mid(0, 200))
        if (const QVariantMap t = Tracks::shared(v.toMap()); !t.isEmpty())
            queue << t;
    if (queue.isEmpty())
        return false;
    const double now = serverNow();
    double at = state.value("at").toDouble();
    if (!(qAbs(at - now) < 86400000))
        at = now;
    m_queue = queue;
    m_paused = state.value("paused").toBool();
    m_ready = state.value("ready").toBool();
    m_speed = std::clamp(state.value("speed").toDouble(), 0.25, 4.0);
    m_pos = std::clamp(state.value("position").toDouble(), 0.0, 86400.0);
    m_at = at;
    m_hasState = true;
    return true;
}

QVariantList Together::upcoming() const
{
    auto *p = Player::instance();
    QVariantList out;
    const QVariantList q = p->queue();
    for (int i = std::max(0, p->index()); i < q.size() && out.size() < 200; ++i) {
        const QVariantMap t = Tracks::shared(q[i].toMap());
        if (t.isEmpty() && i == p->index())
            return {};
        if (!t.isEmpty())
            out << t;
    }
    return out;
}

QStringList Together::keys(const QVariantList &tracks) const
{
    QStringList out;
    for (const auto &v : tracks)
        out << Tracks::key(v.toMap()) + '/' + v.toMap().value("match").toString();
    return out;
}

// the player reports changes that match the room, so nothing echoes
void Together::apply()
{
    auto *p = Player::instance();
    m_applying = true;
    if (!m_tried.isValid() || Tracks::key(p->track()) != Tracks::key(m_queue[0].toMap()))
        m_tried.start();
    if (keys(upcoming()) != keys(m_queue))
        p->adoptQueue(m_queue);
    if (p->speed() != m_speed)
        p->setSpeed(m_speed);
    if (p->paused() != m_paused)
        p->setPaused(m_paused);
    m_applying = false;
    tick();
}

void Together::localChange(bool force)
{
    if (m_applying || m_room.isEmpty())
        return;
    m_force |= force;
    m_publish.start();
}

void Together::publish()
{
    auto *p = Player::instance();
    const QVariantList queue = upcoming();
    // only real changes move the room clock, or a lagging side pulls all back
    const bool moved = m_force || p->paused() != m_paused || p->speed() != m_speed;
    if (!moved && keys(queue) == keys(m_queue))
        return;
    m_force = false;
    if (queue.isEmpty()) {
        if (p->index() >= 0)
            emit p->error(tr("Your own files can't be played together, only songs from Spotify, YouTube and SoundCloud"));
        return;
    }
    const bool newSong = m_queue.isEmpty() || Tracks::key(queue[0].toMap()) != Tracks::key(m_queue[0].toMap());
    if (newSong || moved) {
        m_pos = newSong ? 0 : p->position();
        m_ready = !p->buffering() && !p->idle();
        m_resendWhenPlaying = !m_ready;
        m_rate = 1;
        p->setRate(1);
    } else {
        m_pos = expected();
    }
    m_queue = queue;
    m_paused = p->paused();
    m_speed = p->speed();
    m_at = serverNow();
    m_hasState = true;
    const QJsonObject state{{"queue", QJsonArray::fromVariantList(queue)}, {"paused", m_paused}, {"speed", m_speed},
                            {"position", m_pos}, {"at", m_at}, {"ready", m_ready}};
    m_ws.sendTextMessage(QJsonDocument(QJsonObject{{"t", "state"}, {"state", state}}).toJson(QJsonDocument::Compact));
}

void Together::tick()
{
    auto *p = Player::instance();
    auto settle = [this, p](double rate) {
        // ease toward the rate so the change cant be heard
        m_rate += std::clamp(rate - m_rate, -0.01, 0.01);
        if (qAbs(m_rate - rate) < 0.001)
            m_rate = rate;
        p->setRate(m_rate);
    };
    const bool roomSong = m_hasState && Tracks::key(p->track()) == Tracks::key(m_queue.value(0).toMap());
    if (roomSong && p->idle() && !p->buffering() && m_tried.isValid() && m_tried.elapsed() > 4000) {
        if (const QString name = fileName(m_queue[0].toMap()); !m_asked.contains(name)) {
            m_asked << name;
            m_ws.sendTextMessage(QJsonDocument(QJsonObject{{"t", "need"}, {"name", name}}).toJson(QJsonDocument::Compact));
        }
    }
    if (roomSong && p->idle() && !p->buffering() && !m_paused && m_tried.isValid() && m_tried.elapsed() > 30000) {
        m_tried.start();
        m_applying = true;
        p->playAt(p->index());
        m_applying = false;
        return settle(1);
    }
    if (!roomSong || !m_ready || p->idle() || p->buffering())
        return settle(1);
    const double want = expected(), drift = want - p->position();
    if (want >= p->duration() - 1 && p->duration() > 0)
        return settle(1);
    // paused, a seek is silent, so it lines up exactly
    if (qAbs(drift) > (m_paused ? 0.05 : 3.0)) {
        m_applying = true;
        p->seek(want);
        m_applying = false;
        m_rate = 1;
        p->setRate(1);
        return;
    }
    settle(m_paused || qAbs(drift) < 0.04 ? 1 : 1 + std::clamp(drift * 0.25, -0.08, 0.08));
}

QUrl Together::fileUrl(const QString &name) const
{
    QString base = relay();
    base.replace(QRegularExpression("^ws"), "http");
    return QUrl(base + "/rooms/" + m_room + "/files/" + name);
}

void Together::offer(const QString &name)
{
    auto *p = Player::instance();
    if (m_room.isEmpty() || m_offered.contains(name))
        return;
    const QVariantList q = p->queue();
    for (int i = std::max(0, p->index()); i < q.size(); ++i) {
        if (fileName(q[i].toMap()) != name || Tracks::shared(q[i].toMap()).isEmpty())
            continue;
        const QString path = p->offlineFile(i);
        auto *file = new QFile(path, this);
        if (path.isEmpty() || !file->open(QIODevice::ReadOnly) || file->size() <= 0 || file->size() > MaxFile
            || Tracks::containerFormat(file->peek(16)).isEmpty()) {
            delete file;
            return;
        }
        m_offered << name;
        QUrl url = fileUrl(name);
        url.setQuery("format=" + Tracks::containerFormat(file->peek(16)));
        QNetworkRequest req(url);
        req.setHeader(QNetworkRequest::ContentTypeHeader, "application/octet-stream");
        req.setHeader(QNetworkRequest::ContentLengthHeader, file->size());
        req.setTransferTimeout(120000);
        auto *reply = m_net.put(req, file);
        file->setParent(reply);
        connect(reply, &QNetworkReply::finished, reply, &QObject::deleteLater);
        return;
    }
}

// opened as the named container, checked so it can never be a playlist
void Together::fetch(const QString &name, const QString &format)
{
    static const QStringList formats{"ogg", "matroska", "mp4", "flac", "wav", "mp3", "aac"};
    auto *p = Player::instance();
    if (m_room.isEmpty() || m_queue.isEmpty() || !m_asked.contains(name) || !formats.contains(format)
        || fileName(m_queue[0].toMap()) != name || Tracks::key(p->track()) != Tracks::key(m_queue[0].toMap()) || !p->idle())
        return;
    m_tried.start();
    m_applying = true;
    p->playFromRelay(fileUrl(name).toString(), format);
    m_applying = false;
}
