#pragma once
#include <QObject>
#include <QQmlEngine>
#include <QSet>
#include <QVariant>

class QNetworkAccessManager;

class Lyrics : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QVariantList lines READ lines NOTIFY linesChanged)
    Q_PROPERTY(bool synced READ synced NOTIFY linesChanged)
    Q_PROPERTY(QString source READ source NOTIFY linesChanged)
    Q_PROPERTY(QString status READ status NOTIFY statusChanged)
    Q_PROPERTY(int current READ current NOTIFY currentChanged)

public:
    explicit Lyrics(QObject *parent);
    static Lyrics *create(QQmlEngine *, QJSEngine *);
    static Lyrics *instance() { return s_instance; }

    QVariantList lines() const { return m_lines; }
    bool synced() const { return m_synced; }
    QString source() const { return m_source; }
    QString status() const { return m_status; }
    int current() const { return m_current; }

    void provide(const QString &key, const QString &body, bool synced, const QString &source);
    Q_INVOKABLE void reload();

    static QVariantMap guessFromTitle(const QString &title);

signals:
    void linesChanged();
    void statusChanged();
    void currentChanged();
    void wanted(const QVariantMap &track);

private:
    void load();
    void clear();
    void fetchLrclib(const QVariantMap &track, const QString &key);
    void fetchCaptions(const QString &videoId, const QString &key);
    void fetchYtMusic(const QString &videoId, const QString &key);
    void setStatus(const QString &s);
    void updateCurrent();

    static Lyrics *s_instance;
    QNetworkAccessManager *m_net;
    QString m_key, m_source, m_status = QStringLiteral("idle");
    QVariantList m_lines;
    QList<double> m_times;
    QSet<QString> m_captionsTried;
    bool m_synced = false;
    int m_current = -1;
};
