#pragma once

// TagLib wants utf-16 on windows, char* there means the ansi code page
#ifdef _WIN32
#define TAGLIB_PATH(p) reinterpret_cast<const wchar_t *>((p).utf16())
#else
#define TAGLIB_PATH(p) QFile::encodeName(p).constData()
#endif
#include <QVariant>

namespace Tracks {
QVariantMap fromUrl(const QString &text);
QString key(const QVariantMap &track);
QString playable(const QVariantMap &track);
bool audioSource(const QVariantMap &track);
QVariantList open(const QString &pathOrUrl);
bool isMediaFile(const QString &path);
bool isAudioFile(const QString &path);
QVariantList parsePlaylist(const QString &text, const QString &baseDir);
QVariantList parseLrc(const QString &text);
QString ytdlp();
QString downloadFolder();
QVariantMap fromYtdlp(const QVariantMap &entry);
QList<int> duplicates(const QVariantList &tracks);
// keeps only the safe fields of a track from someone else
QVariantMap shared(const QVariantMap &track);
QString containerFormat(const QByteArray &head);
QString bestMatch(const QVariantMap &song, const QVariantList &candidates, double maxDiff);
QString captionsToLrc(const QByteArray &json3);
QString formatTime(double seconds);
}
