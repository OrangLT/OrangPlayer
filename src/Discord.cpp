#include "Discord.h"
#include "Player.h"
#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSettings>
#include <QUuid>
#include <QtEndian>
#ifndef Q_OS_WIN
#include <sys/stat.h>
#endif

static Discord *s_instance = nullptr;
static const char AppId[] = "1555935457726955561";

Discord *Discord::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Discord::Discord(QObject *parent) : QObject(parent), m_socket(new QLocalSocket(this))
{
    s_instance = this;
    QSettings settings;
    m_enabled = settings.value("discord/enabled", false).toBool();

    // also notices when another app takes over the socket
    m_retry.setInterval(10000);
    connect(&m_retry, &QTimer::timeout, this, &Discord::connectToDiscord);
    m_debounce.setSingleShot(true);
    // discord allows 5 updates per 20 s
    m_debounce.setInterval(1500);
    connect(&m_debounce, &QTimer::timeout, this, &Discord::update);

    connect(m_socket, &QLocalSocket::readyRead, this, &Discord::read);
    connect(m_socket, &QLocalSocket::disconnected, this, [this] {
        m_buffer.clear();
        if (m_ready) {
            m_ready = false;
            emit connectedChanged();
        }
        if (m_enabled)
            m_retry.start();
    });

    auto *player = Player::instance();
    for (auto sig : {&Player::trackChanged, &Player::pausedChanged, &Player::idleChanged, &Player::durationChanged})
        connect(player, sig, &m_debounce, qOverload<>(&QTimer::start));
    connect(player, &Player::positionChanged, this, [this, player] {
        static double last = 0;
        if (qAbs(player->position() - last) > 3)
            m_debounce.start();
        last = player->position();
    });

    if (m_enabled)
        connectToDiscord();
}

void Discord::setEnabled(bool on)
{
    if (on == m_enabled)
        return;
    m_enabled = on;
    QSettings().setValue("discord/enabled", on);
    emit settingsChanged();
    on ? connectToDiscord() : disconnectFromDiscord();
}

void Discord::disconnectFromDiscord()
{
    m_retry.stop();
    m_socket->abort();
    if (m_ready) {
        m_ready = false;
        emit connectedChanged();
    }
}

void Discord::connectToDiscord()
{
    if (!m_enabled)
        return;
#ifndef Q_OS_WIN
    // OrangChat puts its relay in front of Discord, reconnect to reach it
    struct stat st;
    if (m_socket->state() == QLocalSocket::ConnectedState
        && (stat(m_path.toLocal8Bit().constData(), &st) != 0 || st.st_ino != m_ino))
        m_socket->abort();
#endif
    if (m_socket->state() != QLocalSocket::UnconnectedState)
        return;
#ifdef Q_OS_WIN
    // qt adds the \\.\pipe\ prefix itself
    for (const QString &dir : {QString()}) {
        for (int i = 0; i < 10; ++i) {
            const QString path = "discord-ipc-" + QString::number(i);
#else
    const QString runtime = qEnvironmentVariable("XDG_RUNTIME_DIR", QDir::tempPath());
    for (const QString &dir : {runtime, runtime + "/app/com.discordapp.Discord", runtime + "/snap.discord"}) {
        for (int i = 0; i < 10; ++i) {
            const QString path = dir + "/discord-ipc-" + QString::number(i);
            if (!QFileInfo::exists(path))
                continue;
#endif
            m_socket->connectToServer(path);
            if (m_socket->waitForConnected(500)) {
#ifndef Q_OS_WIN
                struct stat st;
                m_path = path;
                m_ino = stat(path.toLocal8Bit().constData(), &st) == 0 ? st.st_ino : 0;
                m_retry.start();
#else
                m_retry.stop();
#endif
                send(0, {{"v", 1}, {"client_id", AppId}});
                return;
            }
            m_socket->abort();
        }
    }
    m_retry.start();
}

void Discord::send(int op, const QJsonObject &body)
{
    const QByteArray json = QJsonDocument(body).toJson(QJsonDocument::Compact);
    QByteArray frame(8, 0);
    qToLittleEndian<quint32>(op, frame.data());
    qToLittleEndian<quint32>(json.size(), frame.data() + 4);
    m_socket->write(frame + json);
}

void Discord::read()
{
    m_buffer += m_socket->readAll();
    while (m_buffer.size() >= 8) {
        const quint32 op = qFromLittleEndian<quint32>(m_buffer.constData());
        const quint32 len = qFromLittleEndian<quint32>(m_buffer.constData() + 4);
        if (quint32(m_buffer.size()) < 8 + len)
            return;
        const QJsonObject o = QJsonDocument::fromJson(m_buffer.mid(8, len)).object();
        m_buffer.remove(0, 8 + len);
        if (op == 1 && o["evt"] == "READY") {
            m_ready = true;
            emit connectedChanged();
            update();
        } else if (op == 2) {
            qWarning().noquote() << "[discord]" << o["message"].toString();
            m_socket->abort();
        } else if (op == 3) {
            send(4, o);
        }
    }
}

void Discord::update()
{
    if (!m_ready)
        return;
    auto *player = Player::instance();
    const QVariantMap t = player->track();
    QJsonObject args{{"pid", QCoreApplication::applicationPid()}};
    if (!t.isEmpty() && !player->idle() && !player->paused()) {
        QJsonObject activity{{"type", 2},
                             {"details", t.value("title").toString().left(128)},
                             {"state", t.value("artist").toString().left(128)}};
        if (const double d = player->duration(); d > 0) {
            const qint64 now = QDateTime::currentMSecsSinceEpoch();
            const qint64 start = now - qint64(player->position() * 1000);
            activity["timestamps"] = QJsonObject{{"start", start}, {"end", start + qint64(d * 1000)}};
        }
        QJsonObject assets;
        if (const QString art = t.value("art").toString(); art.startsWith("https://"))
            assets["large_image"] = art;
        if (const QString album = t.value("album").toString(); !album.isEmpty())
            assets["large_text"] = album.left(128);
        if (!assets.isEmpty())
            activity["assets"] = assets;
        args["activity"] = activity;
    }
    send(1, {{"cmd", "SET_ACTIVITY"}, {"args", args}, {"nonce", QUuid::createUuid().toString(QUuid::WithoutBraces)}});
}
