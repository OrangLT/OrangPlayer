#pragma once
#include <QObject>
#include <QQmlEngine>
#include <QSet>
#include <QVariant>

class Library : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QStringList folders READ folders NOTIFY foldersChanged)
    Q_PROPERTY(bool scanning READ scanning NOTIFY scanningChanged)
    Q_PROPERTY(QVariantList playlists READ playlists NOTIFY playlistsChanged)
    Q_PROPERTY(int revision READ revision NOTIFY changed)
    Q_PROPERTY(int likesRevision READ likesRevision NOTIFY likesChanged)
    Q_PROPERTY(int historyRevision READ historyRevision NOTIFY historyChanged)
    Q_PROPERTY(int listsRevision READ listsRevision NOTIFY listsChanged)

public:
    explicit Library(QObject *parent);
    static Library *create(QQmlEngine *, QJSEngine *);
    static Library *instance() { return s_instance; }

    QStringList folders() const { return m_folders; }
    bool scanning() const { return m_scanning; }
    QVariantList playlists() const { return m_playlists; }
    int revision() const { return m_revision; }
    int likesRevision() const { return m_likesRevision; }
    int historyRevision() const { return m_historyRevision; }
    int listsRevision() const { return m_listsRevision; }

    Q_INVOKABLE QString listImage(const QString &list) const { return m_listImages.value(list); }
    Q_INVOKABLE bool setListImage(const QString &list, const QString &fileUrl);
    Q_INVOKABLE QVariantList ordered(const QString &list, const QVariantList &tracks) const;
    Q_INVOKABLE bool hasOrder(const QString &list) const { return m_listOrders.contains(list); }
    Q_INVOKABLE void setOrder(const QString &list, const QStringList &keys);

    Q_INVOKABLE void addFolder(const QString &pathOrUrl);
    Q_INVOKABLE void removeFolder(const QString &path);
    Q_INVOKABLE void rescan();

    Q_INVOKABLE QVariantList localTracks(const QString &query = {}, bool everything = false, const QString &sort = {},
                                         bool reverse = false, const QStringList &sources = {}) const;
    Q_INVOKABLE QVariantList albums() const;
    Q_INVOKABLE QVariantList artists() const;
    Q_INVOKABLE QVariantList albumTracks(const QString &album, const QString &albumArtist) const;
    Q_INVOKABLE QVariantList artistTracks(const QString &artist) const;

    Q_INVOKABLE int createPlaylist(const QString &name, const QVariantList &tracks = {});
    Q_INVOKABLE void renamePlaylist(int id, const QString &name);
    Q_INVOKABLE void deletePlaylist(int id);
    Q_INVOKABLE void setPinned(int id, bool pinned);
    Q_INVOKABLE QVariantMap playlist(int id) const;
    Q_INVOKABLE QVariantList playlistTracks(int id) const;
    Q_INVOKABLE int addToPlaylist(int id, const QVariantList &tracks);
    Q_INVOKABLE void removeFromPlaylist(int id, int position);
    Q_INVOKABLE void movePlaylistItem(int id, int from, int to);
    Q_INVOKABLE QVariantList duplicates(int id) const;
    Q_INVOKABLE bool exportPlaylist(int id, const QString &fileUrl) const;
    Q_INVOKABLE int importPlaylistFile(const QString &fileUrl);

    Q_INVOKABLE bool isLiked(const QString &key) const { return m_liked.contains(key); }
    Q_INVOKABLE void setLiked(const QVariantMap &track, bool liked);
    Q_INVOKABLE QVariantList likedTracks() const;
    void mirrorLikes(const QString &source, const QVariantList &tracks);
    Q_INVOKABLE QVariantList recentTracks(int limit = 20) const;
    QHash<QString, int> playCounts() const;

    void setLocalPath(const QString &key, const QString &path);
    Q_INVOKABLE QString localCopy(const QString &key) const;
    Q_INVOKABLE QVariantList downloadedTracks() const;
    Q_INVOKABLE bool editTags(const QVariantMap &track, const QVariantMap &fields);
    static bool writeTags(const QString &path, const QVariantMap &fields, const QByteArray &cover = {}, const QString &coverMime = {});

    Q_INVOKABLE void saveTrack(const QVariantMap &track);
    Q_INVOKABLE QVariantMap track(const QString &key) const;
    QVariantMap fileTrack(const QString &path) const;

    QVariantMap cachedLyrics(const QString &key) const;
    void cacheLyrics(const QString &key, const QString &body, bool synced, const QString &source);

signals:
    void foldersChanged();
    void scanningChanged();
    void playlistsChanged();
    void changed();
    void likesChanged();
    void historyChanged();
    void listsChanged();
    void likeToggled(const QVariantMap &track, bool liked);

private:
    void openDatabase();
    void loadPlaylists();
    void addHistory(const QVariantMap &track);
    QVariantList tracksFromQuery(const QString &sql, const QVariantList &binds = {}) const;
    void bumpPlaylist(int id);

    static Library *s_instance;
    QStringList m_folders;
    bool m_scanning = false, m_rescanQueued = false;
    QVariantList m_playlists;
    QSet<QString> m_liked;
    int m_revision = 0, m_likesRevision = 0, m_historyRevision = 0, m_listsRevision = 0;
    QHash<QString, QString> m_listImages;
    QHash<QString, QStringList> m_listOrders;
};
