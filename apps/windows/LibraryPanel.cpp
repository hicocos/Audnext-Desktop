#include "pch.h"
#include "MainWindow.xaml.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

void MainWindow::setupLibrary() {
    DiscoverButton().Click([this](auto&&,auto&&) { requestPanel("discover"); });
    ReadingTools().Click([this](auto&&,auto&&) { requestPanel("tools"); });
    Bookmarks().Click([this](auto&&,auto&&) { requestPanel("marks"); });
    MoreTools().Click([this](auto&&,auto&&) { requestPanel("album.tools"); });
    InboxButton().Click([this](auto&&, auto&&) {
        requestPanel(announcementFirst_ ? "inbox.announcement" : "inbox");
    });
    LibraryClose().Click([this](auto&&,auto&&) { if (!busy_) closeLibrary(); });
    LibraryOverlay().KeyDown([this](auto&&, auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Escape && !busy_) {
            args.Handled(true);
            closeLibrary();
        }
    });
}
void MainWindow::closeLibrary() {
    LibraryOverlay().Visibility(Visibility::Collapsed);
    LibraryRows().Children().Clear();
    LibraryTitle().Text(L"");
    LibraryNote().Text(L"");
    LibraryWait().IsActive(false);
    Workspace().IsHitTestVisible(true);
    TransportBar().IsHitTestVisible(true);
    badgeDelay_ = 0;
}
void MainWindow::updateBadge(PanelData const& data) {
    ReadingTools().Content(box_value(hstring(data.next.empty() ? L"我的收听" : L"我的收听 · 更新")));
    announcementFirst_ = data.value == 0 && data.flags != 0;
    InboxBadge().Text(data.value ? winrt::to_hstring(data.title) : hstring(L"消息"));
    NoticeDot().Visibility(announcementFirst_ ? Visibility::Visible : Visibility::Collapsed);
    InboxBadge().Tag(box_value(true));
}
void MainWindow::renderLibrary(PanelData const& data) {
    Workspace().IsHitTestVisible(false);
    TransportBar().IsHitTestVisible(false);
    LibraryOverlay().Visibility(Visibility::Visible);
    LibraryTitle().Text(winrt::to_hstring(data.title));
    LibraryNote().Text(winrt::to_hstring(data.note));
    LibraryRows().Children().Clear();
    auto appendActions = [this](StackPanel const& target, auto const& commands) {
        StackPanel line{nullptr};
        double used = 0;
        for (auto const& cmd : commands) {
            Button b;
            b.Content(box_value(winrt::to_hstring(cmd.label)));
            b.Click([weak=get_weak(), cmd](auto&&,auto&&) {
                if (auto self=weak.get()) self->performPanel(cmd);
            });
            auto w = 34.0 + 14.0 * winrt::to_hstring(cmd.label).size();
            if (!line || used + w > 535.0) {
                line = StackPanel();
                line.Orientation(Orientation::Horizontal);
                line.Spacing(8);
                target.Children().Append(line);
                used = 0;
            }
            line.Children().Append(b);
            used += w;
        }
    };
    appendActions(LibraryRows(), data.actions);
    for (auto const& row : data.rows) {
        Border card;
        card.CornerRadius({10,10,10,10});
        card.Padding({16,13,16,13});
        card.Background(Microsoft::UI::Xaml::Media::SolidColorBrush(Windows::UI::Color{18,110,130,170}));
        StackPanel content;
        content.Spacing(8);
        auto text = [&](std::string const& value, double size, double opacity) {
            if (value.empty()) return;
            TextBlock field;
            field.Text(winrt::to_hstring(value));
            field.TextWrapping(TextWrapping::Wrap);
            field.IsTextSelectionEnabled(true);
            field.FontSize(size);
            field.Opacity(opacity);
            content.Children().Append(field);
        };
        text(row.title,17,1);
        text(row.info,13,0.75);
        text(row.detail,15,1);
        appendActions(content, row.actions);
        card.Child(content);
        LibraryRows().Children().Append(card);
    }
    LibraryScroll().ScrollToVerticalOffset(0);
    LibraryClose().Focus(FocusState::Programmatic);
}

winrt::fire_and_forget MainWindow::performPanel(PanelCommand command) {
    auto lifetime=get_strong();
    if (busy_) co_return;
    try {
        if (!command.confirm.empty() || !command.prompt.empty()) {
            ContentDialog dialog;
            dialog.XamlRoot(Root().XamlRoot());
            dialog.Title(box_value(winrt::to_hstring(command.label)));
            dialog.CloseButtonText(L"取消");
            dialog.PrimaryButtonText(L"确认");
            TextBox input;
            if (!command.prompt.empty()) {
                input.Header(box_value(winrt::to_hstring(command.prompt)));
                input.Text(winrt::to_hstring(command.value));
                dialog.Content(input);
            } else {
                dialog.Content(box_value(winrt::to_hstring(command.confirm)));
                dialog.DefaultButton(ContentDialogButton::Close);
            }
            if (co_await dialog.ShowAsync() != ContentDialogResult::Primary) co_return;
            if (!command.prompt.empty()) command.value=winrt::to_string(input.Text());
        }
        if (LibraryOverlay().Visibility() == Visibility::Visible)
            requestPanel(command.action, command.key, command.value, command.arg);
    } catch (hresult_error const&) { LibraryNote().Text(L"操作失败，请重试"); }
}
}
