#include "VideoItem.h"
#include "Player.h"
#include <QGuiApplication>
#include <QOpenGLContext>
#include <QOpenGLFramebufferObject>
#include <QQuickOpenGLUtils>
#include <QtGui/qguiapplication_platform.h>
#include <mpv/render_gl.h>

namespace {
void *procAddress(void *, const char *name)
{
    auto *ctx = QOpenGLContext::currentContext();
    return ctx ? reinterpret_cast<void *>(ctx->getProcAddress(name)) : nullptr;
}

class VideoRenderer : public QQuickFramebufferObject::Renderer
{
public:
    VideoRenderer() = default;
    ~VideoRenderer() override
    {
        if (m_ctx)
            mpv_render_context_free(m_ctx);
    }

    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override
    {
        if (!m_ctx && Player::instance())
            init();
        return QQuickFramebufferObject::Renderer::createFramebufferObject(size);
    }

    void render() override
    {
        if (!m_ctx)
            return;
        auto *fbo = framebufferObject();
        mpv_opengl_fbo target{int(fbo->handle()), fbo->width(), fbo->height(), 0};
        int flip = 0;
        mpv_render_param params[] = {
            {MPV_RENDER_PARAM_OPENGL_FBO, &target},
            {MPV_RENDER_PARAM_FLIP_Y, &flip},
            {MPV_RENDER_PARAM_INVALID, nullptr},
        };
        mpv_render_context_render(m_ctx, params);
        QQuickOpenGLUtils::resetOpenGLState();
    }

private:
    void init()
    {
        mpv_opengl_init_params gl{procAddress, nullptr};
        QList<mpv_render_param> params{
            {MPV_RENDER_PARAM_API_TYPE, const_cast<char *>(MPV_RENDER_API_TYPE_OPENGL)},
            {MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl},
        };
#ifndef Q_OS_WIN
        if (auto *x11 = qApp->nativeInterface<QNativeInterface::QX11Application>())
            params.append({MPV_RENDER_PARAM_X11_DISPLAY, x11->display()});
        if (auto *wl = qApp->nativeInterface<QNativeInterface::QWaylandApplication>())
            params.append({MPV_RENDER_PARAM_WL_DISPLAY, wl->display()});
#endif
        params.append({MPV_RENDER_PARAM_INVALID, nullptr});
        if (mpv_render_context_create(&m_ctx, Player::instance()->handle(), params.data()) < 0) {
            qWarning("Video output is already in use by another view");
            m_ctx = nullptr;
            return;
        }
        mpv_render_context_set_update_callback(m_ctx, [](void *) {
            QMetaObject::invokeMethod(Player::instance(), &Player::frameReady, Qt::QueuedConnection);
        }, nullptr);
        QMetaObject::invokeMethod(Player::instance(), &Player::videoOutputReady, Qt::QueuedConnection);
    }

    mpv_render_context *m_ctx = nullptr;
};

}

VideoItem::VideoItem(QQuickItem *parent) : QQuickFramebufferObject(parent)
{
    connect(Player::instance(), &Player::frameReady, this, &QQuickItem::update);
}

QQuickFramebufferObject::Renderer *VideoItem::createRenderer() const
{
    return new VideoRenderer;
}
