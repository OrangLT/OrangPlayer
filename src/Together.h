#pragma once
#include <QElapsedTimer>
#include <QNetworkAccessManager>
#include <QObject>
#include <QSet>
#include <QQmlEngine>
#include <QTimer>
#include <QVariant>
#include <QWebSocket>

class Together : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(bool active READ active NOTIFY changed)
    Q_PROPERTY(bool connecting READ connecting NOTIFY changed)
    Q_PROPERTY(QString room READ room NOTIFY changed)
    Q_PROPERTY(int members READ members NOTIFY changed)
    Q_PROPERTY(QString link READ link NOTIFY changed)

public:
    explicit Together(QObject *parent);
    static Together *create(QQmlEngine *, QJSEngine *);

    bool active() const { return !m_room.isEmpty() || m_connecting; }
    bool connecting() const { return m_connecting; }
    QString room() const { return m_room; }
    int members() const { return m_members; }
    QString link() const { return m_room.isEmpty() ? QString() : "https://player.oranges.lt/join/" + m_room; }

    Q_INVOKABLE void start();
    Q_INVOKABLE bool join(const QString &codeOrLink);
    Q_INVOKABLE void leave();

signals:
    void changed();

private:
    void open(const QString &room);
    void received(const QString &text);
    bool take(const QVariantMap &state);
    void apply();
    void tick();
    void localChange(bool force = false);
    void publish();
    QVariantList upcoming() const;
    QStringList keys(const QVariantList &tracks) const;
    double serverNow() const;
    double expected() const;
    void ping();
    void offer(const QString &name);
    void fetch(const QString &name, const QString &format);
    QUrl fileUrl(const QString &name) const;

    QWebSocket m_ws;
    QNetworkAccessManager m_net;
    QSet<QString> m_asked, m_offered;
    QElapsedTimer m_tried;
    QTimer m_ping, m_tick, m_publish;
    QString m_room, m_joining;
    int m_members = 0, m_retries = 0, m_pings = 0;
    bool m_connecting = false, m_applying = false, m_force = false, m_resendWhenPlaying = false;
    QList<QPair<double, double>> m_clock;
    double m_offset = 0;
    bool m_hasState = false, m_paused = true, m_ready = false;
    QVariantList m_queue;
    double m_speed = 1, m_pos = 0, m_at = 0, m_rate = 1;
};
