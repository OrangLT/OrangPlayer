#pragma once
#include <QElapsedTimer>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QTimer>
#include <QQmlEngine>
#include <QVariant>
#include <mpv/client.h>
#include "Tracks.h"

class QNetworkAccessManager;
class QProcess;

class Player : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QVariantMap track READ track NOTIFY trackChanged)
    Q_PROPERTY(QVariantList queue READ queue NOTIFY queueChanged)
    Q_PROPERTY(int index READ index NOTIFY trackChanged)
    Q_PROPERTY(double position READ position NOTIFY positionChanged)
    Q_PROPERTY(double duration READ duration NOTIFY durationChanged)
    Q_PROPERTY(bool paused READ paused WRITE setPaused NOTIFY pausedChanged)
    Q_PROPERTY(bool idle READ idle NOTIFY idleChanged)
    Q_PROPERTY(bool buffering READ buffering NOTIFY bufferingChanged)
    Q_PROPERTY(double volume READ volume WRITE setVolume NOTIFY volumeChanged)
    Q_PROPERTY(bool muted READ muted WRITE setMuted NOTIFY mutedChanged)
    Q_PROPERTY(double speed READ speed WRITE setSpeed NOTIFY speedChanged)
    Q_PROPERTY(bool audioOnly READ audioOnly WRITE setAudioOnly NOTIFY audioOnlyChanged)
    Q_PROPERTY(bool hasVideo READ hasVideo NOTIFY hasVideoChanged)
    Q_PROPERTY(bool canVideo READ canVideo NOTIFY hasVideoChanged)
    Q_PROPERTY(QString stream READ stream NOTIFY hasVideoChanged)
    Q_PROPERTY(bool shuffle READ shuffle WRITE setShuffle NOTIFY shuffleChanged)
    Q_PROPERTY(QString repeat READ repeat WRITE setRepeat NOTIFY repeatChanged)
    Q_PROPERTY(QString origin READ origin NOTIFY queueChanged)
    Q_PROPERTY(double crossfade READ crossfade WRITE setCrossfade NOTIFY crossfadeChanged)
    Q_PROPERTY(bool sponsorBlock MEMBER m_sponsorBlock NOTIFY sponsorBlockChanged)
    Q_PROPERTY(bool trimSilence READ trimSilence WRITE setTrimSilence NOTIFY trimSilenceChanged)

public:
    // no default arg, or qml builds a second player instead of using create()
    explicit Player(QObject *parent);
    ~Player() override;

    static Player *create(QQmlEngine *, QJSEngine *);
    static Player *instance() { return s_instance; }
    mpv_handle *handle() const { return m_mpv; }

    QVariantMap track() const { return m_index >= 0 && m_index < m_queue.size() ? m_queue[m_index].toMap() : QVariantMap(); }
    QVariantList queue() const { return m_queue; }
    int index() const { return m_index; }
    double position() const { return m_position; }
    double duration() const { return m_duration; }
    bool paused() const { return m_paused; }
    bool idle() const { return m_idle; }
    bool buffering() const { return m_buffering; }
    double volume() const { return m_volume; }
    bool muted() const { return m_muted; }
    double speed() const { return m_speed; }
    bool audioOnly() const { return m_audioOnly; }
    bool hasVideo() const { return m_hasVideo && !m_remote; }
    bool canVideo() const;
    QString stream() const { return m_stream; }
    bool shuffle() const { return m_shuffle; }
    QString repeat() const { return m_repeat; }
    QString origin() const { return m_origin; }
    double crossfade() const { return m_crossfade; }
    void saveSession();
    void setCrossfade(double seconds);
    bool trimSilence() const { return m_trimSilence; }
    void setTrimSilence(bool on);

    void setPaused(bool p);
    void setVolume(double v);
    void setMuted(bool m);
    void setSpeed(double s);
    void setAudioOnly(bool a);
    void setShuffle(bool s);
    void setRepeat(const QString &r);

    Q_INVOKABLE QVariantMap trackFromUrl(const QString &text) const { return Tracks::fromUrl(text); }
    Q_INVOKABLE QString formatTime(double seconds) const { return Tracks::formatTime(seconds); }
    Q_INVOKABLE QVariantList expand(const QStringList &items) const;
    Q_INVOKABLE void copyText(const QString &text) const;

    Q_INVOKABLE void playTracks(const QVariantList &tracks, int start = 0, const QString &origin = {}, int shuffle = -1);
    Q_INVOKABLE void playAt(int i);
    Q_INVOKABLE void enqueue(const QVariantMap &track);
    Q_INVOKABLE void playNext(const QVariantMap &track);
    Q_INVOKABLE void removeAt(int i);
    Q_INVOKABLE void move(int from, int to);
    Q_INVOKABLE void clearQueue();
    Q_INVOKABLE void next();
    Q_INVOKABLE void previous();
    Q_INVOKABLE void togglePause() { setPaused(!m_paused); }
    Q_INVOKABLE void seek(double seconds);
    Q_INVOKABLE void stop();
    void videoOutputReady();
    void remoteEvent(const QString &event, const QString &uri, double position);
    Q_INVOKABLE void updateTrack(const QVariantMap &fields);
    Q_INVOKABLE void setAudioEffects(const QVariantList &eq, double balance, double width = 1);
    Q_INVOKABLE void setVideoAdjust(const QString &name, int value);
    void setRate(double rate);
    void setShared(bool shared);
    void adoptQueue(const QVariantList &tracks);
    QString cachePath(const QVariantMap &track) const;
    QString offlineFile(int i);
    void playFromRelay(const QString &url, const QString &format);

signals:
    void trackChanged();
    void queueChanged();
    void positionChanged();
    void durationChanged();
    void pausedChanged();
    void idleChanged();
    void bufferingChanged();
    void volumeChanged();
    void mutedChanged();
    void speedChanged();
    void audioOnlyChanged();
    void hasVideoChanged();
    void shuffleChanged();
    void repeatChanged();
    void crossfadeChanged();
    void sponsorBlockChanged();
    void trimSilenceChanged();
    void error(const QString &message);
    void segmentSkipped(const QString &category);
    void finished(const QVariantMap &track);
    void frameReady();
    void seeked();

private:
    void load(double start = 0, bool keepPaused = false);
    QVariantMap resolve(int i);
    bool playsRemote(const QVariantMap &t) const;
    bool offline() const;
    bool onDisk(const QVariantMap &t) const;
    void skipOffline();
    QStringList fileOptions(const QVariantMap &t) const;
    QString url(const QVariantMap &t) const;
    void findMatch(const QVariantMap &t);
    void cacheAudio(const QVariantMap &t);
    void cacheAhead();
    void addVideo(const QVariantMap &t);
    void autoplay();
    void startedFile(const QVariantMap &t, double start = 0);
    void preloadNext();
    void advance();
    void skipAfterError();
    void seekTo(double seconds);
    void command(const QStringList &args) { command(m_active, args); }
    void command(mpv_handle *h, const QStringList &args);
    void observe(mpv_handle *h);
    void handleEvents();
    void handleProperty(mpv_event_property *p);
    int nextIndex() const;
    mpv_handle *spare();
    bool fadeable(const QVariantMap &t) const;
    void maybeCrossfade(bool now = false);
    void findSilentEnd(const QVariantMap &t);
    void fadeStep();
    void endFade();
    void syncSettings(mpv_handle *h);
    double played() const { return m_speed * m_rate * m_skip; }
    void silence(const QVariantMap &meta);
    void fetchSegments(const QString &id);
    void setQueue(const QVariantList &q);
    void shuffleAfterCurrent();
    void restoreSession();

    static Player *s_instance;
    mpv_handle *m_mpv = nullptr;
    mpv_handle *m_aux = nullptr;
    mpv_handle *m_active = nullptr;
    QString m_af;
    mpv_handle *m_fadeOut = nullptr;
    QNetworkAccessManager *m_net = nullptr;
    QVariantList m_queue, m_unshuffled;
    int m_index = -1;
    double m_position = 0, m_duration = 0, m_volume = 100, m_speed = 1;
    bool m_paused = false, m_idle = true, m_buffering = false, m_muted = false;
    bool m_audioOnly = false, m_hasVideo = false, m_fileHasVideo = false, m_shuffle = false;
    bool m_remote = false, m_shared = false;
    double m_rate = 1;
    double m_skip = 1;
    bool m_trimSilence = false;
    int m_preloaded = -1;
    QString m_preloadedUrl;
    double m_crossfade = 0;
    bool m_fading = false, m_noFade = false;
    QElapsedTimer m_fadeClock;
    QTimer *m_fadeTimer = nullptr;
    QString m_repeat = QStringLiteral("off");
    QString m_autoplayFor;
    QString m_origin;
    int m_errorsInARow = 0;
    bool m_sponsorBlock = true;
    // videoDuration is 0 if unknown
    struct Segment { double start, end, videoDuration; QString category; };
    QList<Segment> m_segments;
    QStringList m_matching;
    QString m_waitingFor, m_stream;
    double m_waitStart = 0;
    QPointer<QProcess> m_caching, m_videoFetch, m_silenceScan;
    QSet<QString> m_uncacheable;
    double m_audibleEnd = 0;
    double m_resumeAt = 0;
    QTimer m_saveTimer;
};
