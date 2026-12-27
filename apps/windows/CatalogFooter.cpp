#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;

void MainWindow::setupCatalogFooter() {
    auto weak=get_weak();
    PickedCover().Click([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->openAlbum();
    });
    BrowseHeader().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->layoutCatalog();
    });
    BrowserFooter().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->queueGlass();
    });
}

void MainWindow::layoutFooter() {
    if (!finder_) return;
    const bool catalog=currentSection()==AUD_CATALOG && !demo_;
    const double width=BrowseHeader().ActualWidth();
    const bool compact=width<610;
    const bool stacked=width>0 && width<(catalog ? 490:525) && ShelfContent().ActualHeight()>365;
    Grid::SetColumnSpan(FooterSummary(),stacked ? 2:1);
    Grid::SetColumnSpan(Pager(),stacked ? 2:1);
    Grid::SetColumn(Pager(),stacked ? 0:1);
    Grid::SetRow(Pager(),stacked ? 1:0);
    FooterSummary().Margin(stacked ? Thickness{0,0,0,5}:Thickness{});
    Pager().Spacing(catalog ? (compact ? 1:5) : width<720 ? 4:7);
    FooterBody().Padding(catalog ? Thickness{12,7,10,7}:Thickness{});
    FooterBody().MinHeight(catalog ? 60:0);
    FooterGlass().Visibility(catalog ? Visibility::Visible:Visibility::Collapsed);
    FavoriteLabel().Visibility(catalog ? Visibility::Collapsed:Visibility::Visible);
    FavoriteButton().Padding(catalog ? Thickness{9,8,9,8}:Thickness{14,6,14,6});
    Status().TextWrapping(catalog ? TextWrapping::NoWrap:TextWrapping::Wrap);
    Status().TextTrimming(TextTrimming::CharacterEllipsis);
    if (!catalog) PageTrail().Visibility(Visibility::Collapsed);
}

void MainWindow::clearSelectionPreview() {
    PageTrail().Visibility(Visibility::Collapsed);
    PageTrail().Flyout(nullptr);
    PageTrail().Content(nullptr);
    ToolTipService::SetToolTip(PageTrail(),nullptr);
    highlightedBook_.clear();
    PickedTitle().Visibility(Visibility::Collapsed);
    PickedTitle().Text(L"");
    ToolTipService::SetToolTip(PickedTitle(),nullptr);
    PickedArt().Source(nullptr);
    PickedCover().Visibility(Visibility::Collapsed);
    desk::tip(PickedCover(),L"打开选中的专辑");
    Grid::SetColumn(FooterLabels(),0);
    Grid::SetColumnSpan(FooterLabels(),2);
    FooterColour().Visibility(Visibility::Collapsed);
    FooterColour().Source(nullptr);
    reflectedCover_.reset();
}

void MainWindow::reflectSelection() {
    if (currentSection()!=AUD_CATALOG || demo_ || people_) return;
    auto row=selectedBook();
    const bool valid=row>=0 && static_cast<size_t>(row)<rows_.size();
    const auto id=valid ? rows_[row].id:std::string{};
    if (id!=highlightedBook_) {
        highlightedBook_=id;
        PickedCover().Visibility(valid ? Visibility::Visible:Visibility::Collapsed);
        PickedTitle().Visibility(valid ? Visibility::Visible:Visibility::Collapsed);
        Grid::SetColumn(FooterLabels(),valid ? 1:0);
        Grid::SetColumnSpan(FooterLabels(),valid ? 1:2);
        const auto text=valid ? winrt::to_hstring(rows_[row].title):hstring{};
        PickedTitle().Text(text);
        if (valid) {
            ToolTipService::SetToolTip(PickedTitle(),box_value(text+L"\n"+winrt::to_hstring(rows_[row].subtitle)));
            desk::tip(PickedCover(),L"打开专辑 · "+text);
        } else ToolTipService::SetToolTip(PickedTitle(),nullptr);
        if (valid && glassMoves()) {
            PickedCover().TranslationTransition(nullptr);
            PickedCover().Translation({-4,3,0});
            Vector3Transition slide;
            slide.Duration(210ms);
            PickedCover().TranslationTransition(slide);
            PickedCover().Translation({0,0,0});
            PickedTitle().OpacityTransition(nullptr);
            PickedTitle().Opacity(0.38);
            ScalarTransition fade;
            fade.Duration(170ms);
            PickedTitle().OpacityTransition(fade);
            PickedTitle().Opacity(1);
        }
    }
    auto picture=valid && static_cast<size_t>(row)<covers_.size() ? covers_[row].Source():nullptr;
    if (valid && !picture) {
        if (auto paper=jacketPrint(id)) picture=paper.ImageSource();
    }
    PickedArt().Source(picture);
    paintSelection();
}

void MainWindow::updateTrail(hstring const& counter,bool hasNext) {
    if (demo_ || currentSection()!=AUD_CATALOG || (!hasNext && !index_)) {
        PageTrail().Visibility(Visibility::Collapsed);
        return;
    }
    const auto caption=counter.empty() ? hstring(L"第 "+std::to_wstring(index_+1)+L" 页"):counter;
    PageTrail().Content(box_value(caption));
    PageTrail().Visibility(Visibility::Visible);
    desk::tip(PageTrail(),caption+L" · 浏览过的页码");
    MenuFlyout pages;
    // Do not synthesize server cursors. The menu can revisit known anchors
    // and advance one page. Refreshing or editing the query invalidates it.
    auto option=[&](uint32_t target) {
        MenuFlyoutItem item;
        item.Text(hstring((target==index_ ? std::wstring(L"✓  "):std::wstring{})+
                          L"第 "+std::to_wstring(target+1)+L" 页"));
        item.IsEnabled(target!=index_);
        item.Click([weak=get_weak(),old=serial_,target](auto&&,auto&&) {
            if (auto self=weak.get();self && self->serial_==old && !self->busy_ && !self->composing_ &&
                self->ReloadButton().IsEnabled() && self->currentSection()==AUD_CATALOG) self->request(target);
        });
        pages.Items().Append(item);
    };
    if (index_>7) {
        option(0);
        pages.Items().Append(MenuFlyoutSeparator{});
    }
    for (auto i=index_>7 ? index_-6:0u; i<index_; ++i) option(i);
    option(index_);
    if (hasNext && index_<UINT32_MAX) option(index_+1);
    PageTrail().Flyout(pages);
}
}
