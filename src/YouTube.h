#pragma once
#include <QJsonDocument>
#include <QObject>
#include <QQmlEngine>
#include <QVariant>
#include <functional>

class YouTube : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool loggedIn READ loggedIn NOTIFY statusChanged)
    Q_PROPERTY(QString name READ name NOTIFY statusChanged)
    Q_PROPERTY(QString image READ image NOTIFY statusChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QVariantList playlists READ playlists NOTIFY playlistsChanged)
    Q_PROPERTY(QVariantList albums READ albums NOTIFY playlistsChanged)
    Q_PROPERTY(QVariantList home READ home NOTIFY homeChanged)

public:
    explicit YouTube(QObject *parent);
    static YouTube *create(QQmlEngine *, QJSEngine *);

    bool available() const { return !m_helper.isEmpty(); }
    bool loggedIn() const { return m_on; }
    QString name() const { return m_name; }
    QString image() const { return m_image; }
    bool busy() const { return m_busy; }
    QVariantList playlists() const { return m_playlists; }
    QVariantList albums() const { return m_albums; }
    QVariantList home() const { return m_home; }

    Q_INVOKABLE void login();
    Q_INVOKABLE void logout();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void loadPlaylist(const QString &id);

signals:
    void statusChanged();
    void busyChanged();
    void playlistsChanged();
    void homeChanged();
    void playlistLoaded(const QString &id, const QString &name, const QVariantList &tracks);
    void playlistFailed(const QString &id, const QString &error);

private:
    using Done = std::function<void(const QJsonDocument &, const QString &error)>;
    void run(const QStringList &args, const Done &done);
    void syncLikes();
    void save();
    void setBusy(bool b);

    QString m_helper, m_name, m_image;
    bool m_on = false, m_busy = false, m_merged = false;
    QVariantList m_playlists, m_albums, m_home;
};
