#include "Mpris.h"
#include <QUrl>
#include "Player.h"
#include "Tracks.h"
#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusMessage>

void MprisRoot::Raise() { emit raiseRequested(); }
void MprisRoot::Quit() { QCoreApplication::quit(); }

MprisPlayer::MprisPlayer(QObject *parent) : QDBusAbstractAdaptor(parent), m_player(Player::instance())
{
    connect(m_player, &Player::pausedChanged, this, [this] { changed({"PlaybackStatus"}); });
    connect(m_player, &Player::idleChanged, this, [this] { changed({"PlaybackStatus"}); });
    connect(m_player, &Player::trackChanged, this, [this] { ++m_trackNo; changed({"Metadata", "PlaybackStatus"}); });
    connect(m_player, &Player::durationChanged, this, [this] { changed({"Metadata"}); });
    connect(m_player, &Player::volumeChanged, this, [this] { changed({"Volume"}); });
    connect(m_player, &Player::speedChanged, this, [this] { changed({"Rate"}); });
    connect(m_player, &Player::shuffleChanged, this, [this] { changed({"Shuffle"}); });
    connect(m_player, &Player::repeatChanged, this, [this] { changed({"LoopStatus"}); });
    connect(m_player, &Player::positionChanged, this, [this] {
        const double pos = m_player->position();
        if (qAbs(pos - m_lastPos) > 2)
            emit Seeked(position());
        m_lastPos = pos;
    });
}

void MprisPlayer::changed(const QStringList &props)
{
    QVariantMap map;
    for (const QString &p : props)
        map[p] = property(p.toUtf8().constData());
    auto msg = QDBusMessage::createSignal("/org/mpris/MediaPlayer2", "org.freedesktop.DBus.Properties", "PropertiesChanged");
    msg << QStringLiteral("org.mpris.MediaPlayer2.Player") << map << QStringList();
    QDBusConnection::sessionBus().send(msg);
}

QString MprisPlayer::playbackStatus() const
{
    if (m_player->idle() && m_player->track().isEmpty())
        return "Stopped";
    return m_player->paused() ? "Paused" : "Playing";
}

QString MprisPlayer::loopStatus() const
{
    const QString r = m_player->repeat();
    return r == "one" ? "Track" : r == "all" ? "Playlist" : "None";
}

void MprisPlayer::setLoopStatus(const QString &s)
{
    m_player->setRepeat(s == "Track" ? "one" : s == "Playlist" ? "all" : "off");
}

double MprisPlayer::rate() const { return m_player->speed(); }
void MprisPlayer::setRate(double r) { m_player->setSpeed(r); }
bool MprisPlayer::shuffle() const { return m_player->shuffle(); }
void MprisPlayer::setShuffle(bool s) { m_player->setShuffle(s); }
double MprisPlayer::volume() const { return m_player->volume() / 100.0; }
void MprisPlayer::setVolume(double v) { m_player->setVolume(v * 100.0); }
qlonglong MprisPlayer::position() const { return qlonglong(m_player->position() * 1e6); }

QVariantMap MprisPlayer::metadata() const
{
    const QVariantMap t = m_player->track();
    if (t.isEmpty())
        return {{"mpris:trackid", QVariant::fromValue(QDBusObjectPath("/org/mpris/MediaPlayer2/TrackList/NoTrack"))}};
    QVariantMap m{
        {"mpris:trackid", QVariant::fromValue(QDBusObjectPath(QString("/org/orangplayer/track/%1").arg(m_trackNo)))},
        // a missing value is an invalid variant and libdbus aborts on it
        {"xesam:title", t.value("title").toString()},
        {"xesam:url", Tracks::playable(t).startsWith('/') ? QUrl::fromLocalFile(Tracks::playable(t)).toString() : Tracks::playable(t)},
    };
    if (m_player->duration() > 0)
        m["mpris:length"] = qlonglong(m_player->duration() * 1e6);
    if (!t.value("artist").toString().isEmpty())
        m["xesam:artist"] = QStringList{t.value("artist").toString()};
    if (!t.value("album").toString().isEmpty())
        m["xesam:album"] = t.value("album").toString();
    if (!t.value("art").toString().isEmpty())
        m["mpris:artUrl"] = t.value("art").toString();
    return m;
}

void MprisPlayer::Next() { m_player->next(); }
void MprisPlayer::Previous() { m_player->previous(); }
void MprisPlayer::Pause() { m_player->setPaused(true); }
void MprisPlayer::PlayPause() { m_player->togglePause(); }
void MprisPlayer::Stop() { m_player->setPaused(true); m_player->seek(0); }
void MprisPlayer::Play() { m_player->setPaused(false); }
void MprisPlayer::Seek(qlonglong offset) { m_player->seek(m_player->position() + offset / 1e6); }

void MprisPlayer::SetPosition(const QDBusObjectPath &, qlonglong pos)
{
    m_player->seek(pos / 1e6);
}

void MprisPlayer::OpenUri(const QString &uri)
{
    const QVariantList tracks = Tracks::open(uri);
    if (!tracks.isEmpty())
        m_player->playTracks(tracks);
}

MprisRoot *startMpris(QObject *owner)
{
    auto *object = new QObject(owner);
    auto *root = new MprisRoot(object);
    new MprisPlayer(object);
    auto bus = QDBusConnection::sessionBus();
    if (!bus.registerService("org.mpris.MediaPlayer2.orangplayer"))
        bus.registerService(QString("org.mpris.MediaPlayer2.orangplayer.instance%1").arg(QCoreApplication::applicationPid()));
    bus.registerObject("/org/mpris/MediaPlayer2", object, QDBusConnection::ExportAdaptors);
    return root;
}
