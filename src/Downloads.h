#pragma once
#include <QObject>
#include <QPointer>
#include <QProcess>
#include <QQmlEngine>
#include <QVariant>

class QNetworkAccessManager;

class Downloads : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QVariantList items READ items NOTIFY itemsChanged)
    Q_PROPERTY(int active READ active NOTIFY itemsChanged)
    Q_PROPERTY(QString folder READ folder WRITE setFolder NOTIFY settingsChanged)
    Q_PROPERTY(bool autoLiked READ autoLiked WRITE setAutoLiked NOTIFY settingsChanged)
    Q_PROPERTY(QString audioFormat READ audioFormat WRITE setAudioFormat NOTIFY settingsChanged)
    Q_PROPERTY(QString videoFormat READ videoFormat WRITE setVideoFormat NOTIFY settingsChanged)

public:
    explicit Downloads(QObject *parent);
    static Downloads *create(QQmlEngine *, QJSEngine *);
    static Downloads *instance() { return s_instance; }

    QVariantList items() const;
    int active() const;
    QString folder() const { return m_folder; }
    void setFolder(const QString &pathOrUrl);
    bool autoLiked() const { return m_autoLiked; }
    void setAutoLiked(bool on);
    QString audioFormat() const { return m_audioFormat; }
    void setAudioFormat(const QString &format);
    QString videoFormat() const { return m_videoFormat; }
    void setVideoFormat(const QString &format);

    Q_INVOKABLE void add(const QVariantMap &track, bool video = false);
    Q_INVOKABLE void addAll(const QVariantList &tracks);
    Q_INVOKABLE void cancel(const QString &key);
    Q_INVOKABLE void clearFinished();
    Q_INVOKABLE void removeCopy(const QVariantMap &track);
    Q_INVOKABLE QString state(const QString &key) const;
    Q_INVOKABLE bool canDownload(const QVariantMap &track) const;

signals:
    void itemsChanged();
    void settingsChanged();

private:
    struct Item {
        QVariantMap track;
        QString key, state, error, path;
        bool video = false;
        double progress = 0;
        QPointer<QProcess> proc;
    };
    void pump();
    void start(Item &item);
    void finish(const QString &key, int exitCode);
    void tag(const QString &key);
    Item *find(const QString &key);

    static Downloads *s_instance;
    QNetworkAccessManager *m_net;
    QList<Item> m_items;
    QString m_folder, m_audioFormat, m_videoFormat;
    bool m_autoLiked = false;
};
