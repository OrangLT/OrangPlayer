#pragma once
#include <QHash>
#include <QJsonValue>
#include <QObject>
#include <QProcess>
#include <QTimer>
#include <QQmlEngine>
#include <QVariant>
#include <functional>

class Spotify : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool loggedIn READ loggedIn NOTIFY statusChanged)
    Q_PROPERTY(bool premium READ premium NOTIFY statusChanged)
    Q_PROPERTY(QString name READ name NOTIFY statusChanged)
    Q_PROPERTY(QString user READ user NOTIFY statusChanged)
    Q_PROPERTY(QString image READ image NOTIFY statusChanged)
    Q_PROPERTY(bool searchEnabled READ searchEnabled NOTIFY statusChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QVariantList playlists READ playlists NOTIFY playlistsChanged)

public:
    explicit Spotify(QObject *parent);
    ~Spotify() override;
    static Spotify *create(QQmlEngine *, QJSEngine *);
    static Spotify *instance() { return s_instance; }

    bool available() const { return !m_program.isEmpty(); }
    bool loggedIn() const { return m_loggedIn; }
    bool premium() const { return m_premium; }
    QString name() const { return m_name; }
    QString user() const { return m_user; }
    QString image() const { return m_image; }
    bool searchEnabled() const { return m_search; }
    bool busy() const { return m_busy; }
    QVariantList playlists() const { return m_playlists; }

    Q_INVOKABLE void login();
    Q_INVOKABLE void logout();
    Q_INVOKABLE void searchLogin();
    Q_INVOKABLE void searchLogout() { send({{"cmd", "search_logout"}}); }
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void loadPlaylist(const QString &uri, bool fresh = false);
    Q_INVOKABLE void removePlaylist(const QString &uri);
    Q_INVOKABLE void suggest(const QVariantList &seeds, const QVariantList &exclude, const QString &tag);
    void suggest(const QVariantList &seeds, const QVariantList &exclude, std::function<void(const QVariantList &)> done);

    bool canPlay() const { return m_loggedIn && m_premium; }
    void play(const QVariantMap &track, double start, bool paused);
    void cache(const QVariantMap &track) { send({{"cmd", "cache"}, {"uri", "spotify:track:" + track.value("id").toString()}}); }
    void preload(const QVariantMap &track) { send({{"cmd", "preload"}, {"uri", "spotify:track:" + track.value("id").toString()}}); }
    void setPaused(bool paused);
    void seek(double seconds);
    void stop();
    void setEffects(const QVariantList &eq, double balance, double width);
    void setVolume(double volume);

signals:
    void statusChanged();
    void busyChanged();
    void playlistsChanged();
    void playlistLoaded(const QString &uri, const QString &name, const QVariantList &tracks);
    void playlistFailed(const QString &uri, const QString &error);
    void suggested(const QString &tag, const QVariantList &tracks);

private:
    using Reply = std::function<void(const QJsonValue &result, const QString &error)>;
    void start();
    void send(const QVariantMap &msg, Reply reply = {});
    void read();
    void handle(const QJsonObject &o);
    void setBusy(bool b);
    void syncLibrary();
    void saveLists();

    static Spotify *s_instance;
    QString m_program;
    QProcess *m_proc = nullptr;
    QByteArray m_buffer;
    QHash<int, Reply> m_replies;
    int m_nextId = 1, m_restarts = 0;
    bool m_loggedIn = false, m_premium = false, m_search = false, m_busy = false;
    QString m_name, m_user, m_image;
    QVariantList m_playlists, m_liked;
    QHash<QString, QVariantMap> m_playlistCache;
    QMetaObject::Connection m_searchHook;
    QTimer m_saveLists;
};
