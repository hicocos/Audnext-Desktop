#include "pch.h"
#include "MainWindow.xaml.h"
#include <microsoft.ui.xaml.window.h>
#include <commctrl.h>
#include <shellapi.h>
#pragma comment(lib,"Comctl32.lib")
#pragma comment(lib,"Shell32.lib")

namespace winrt::Audnext::implementation {
namespace {
constexpr wchar_t hiddenProperty[]=L"Audnext.Desktop.Background.1";
constexpr UINT trayEvent=WM_APP+0x428;
constexpr UINT restoreEvent=WM_APP+0x429;
constexpr UINT quitCommand=0xE320;
constexpr UINT_PTR subclass=0xAD08;

// Only reactivate the same installed or portable executable on this desktop.
// A separate portable copy and the isolated test processes stay independent.
BOOL CALLBACK findHidden(HWND window,LPARAM found) {
    if (!GetPropW(window,hiddenProperty)) return TRUE;
    DWORD pid{};
    GetWindowThreadProcessId(window,&pid);
    if (!pid || pid==GetCurrentProcessId()) return TRUE;
    HANDLE process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    if (!process) return TRUE;
    wchar_t other[32768]{}, here[32768]{};
    DWORD count=static_cast<DWORD>(std::size(other));
    bool match=QueryFullProcessImageNameW(process,0,other,&count) &&
        GetModuleFileNameW(nullptr,here,static_cast<DWORD>(std::size(here))) &&
        CompareStringOrdinal(here,-1,other,-1,TRUE)==CSTR_EQUAL;
    CloseHandle(process);
    if (!match) return TRUE;
    AllowSetForegroundWindow(pid);
    if (!PostMessageW(window,restoreEvent,0,0)) return TRUE;
    *reinterpret_cast<bool*>(found)=true;
    return FALSE;
}
}

bool activateBackgroundWindow() {
    if (std::wstring_view(GetCommandLineW()).find(L" --")!=std::wstring_view::npos) return false;
    bool found{};
    EnumWindows(findHidden,reinterpret_cast<LPARAM>(&found));
    return found;
}

struct MainWindow::Background {
    HWND window{};
    NOTIFYICONDATAW icon{};
    UINT taskbar{};
    bool attached{}, registered{}, hidden{}, shutdown{}, quitting{};

    bool addIcon() {
        if (registered) return true;
        if (!attached || !icon.hIcon || !Shell_NotifyIconW(NIM_ADD,&icon)) return false;
        registered=true;
        icon.uVersion=NOTIFYICON_VERSION_4;
        if (!Shell_NotifyIconW(NIM_SETVERSION,&icon)) {
            removeIcon();
            return false;
        }
        return true;
    }

    void removeIcon() {
        if (registered) Shell_NotifyIconW(NIM_DELETE,&icon);
        registered=false;
    }

    void foreground() {
        hidden=false;
        RemovePropW(window,hiddenProperty);
        removeIcon();
    }

    // A taskbar restart discards all notification icons. If the shell is
    // unavailable, minimize normally so a running player never becomes lost.
    void hide(MainWindow& owner) {
        if (hidden || quitting || shutdown) return;
        owner.clearReflection();
        if (owner.LoginView().Visibility()==Microsoft::UI::Xaml::Visibility::Visible)
            owner.PasswordInput().Password(L"");
        if (!addIcon() || !SetPropW(window,hiddenProperty,reinterpret_cast<HANDLE>(1))) {
            foreground();
            ShowWindow(window,SW_MINIMIZE);
            return;
        }
        hidden=true;
        ShowWindow(window,SW_HIDE);
    }

    void restore(MainWindow& owner) {
        if (quitting || shutdown) return;
        foreground();
        ShowWindow(window,IsIconic(window) ? SW_RESTORE:SW_SHOW);
        owner.Activate();
        SetForegroundWindow(window);
        if (owner.activePlayer()) {
            if (owner.follows_) owner.renderStatus(owner.audio_);
            owner.renderTransport();
        }
        owner.queueGlass();
    }

    void menu(MainWindow& owner,WPARAM location) {
        HMENU popup=CreatePopupMenu();
        if (!popup) { restore(owner); return; }
        AppendMenuW(popup,MF_STRING,1,L"打开 Audnext");
        SetMenuDefaultItem(popup,1,FALSE);
        if (owner.activePlayer())
            AppendMenuW(popup,MF_STRING | (owner.busy_ ? MF_GRAYED:0),2,owner.audio_.state==3 ? L"继续播放":L"暂停播放");
        AppendMenuW(popup,MF_SEPARATOR,0,nullptr);
        AppendMenuW(popup,MF_STRING,3,L"退出 Audnext");
        POINT point{static_cast<short>(LOWORD(location)),static_cast<short>(HIWORD(location))};
        if (point.x==-1 && point.y==-1) GetCursorPos(&point);
        SetForegroundWindow(window);
        const auto selected=TrackPopupMenu(popup,TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            point.x,point.y,0,window,nullptr);
        DestroyMenu(popup);
        PostMessageW(window,WM_NULL,0,0);
        if (!hidden || quitting) return;
        if (selected==1) restore(owner);
        else if (selected==2 && owner.activePlayer() && !owner.busy_)
            owner.audio(Action::Control,owner.audio_.state==3 ? 2:1);
        else if (selected==3) owner.quitApplication();
    }

    static LRESULT CALLBACK dispatch(HWND handle,UINT message,WPARAM wp,LPARAM lp,UINT_PTR id,DWORD_PTR data) noexcept {
        try {
            auto owner=reinterpret_cast<MainWindow*>(data)->get_strong();
            auto state=owner->background_;
            if (state && id==subclass) {
                if (message==WM_NCDESTROY) {
                    state->foreground();
                    state->attached=false;
                    RemoveWindowSubclass(handle,dispatch,id);
                } else if (message==WM_QUERYENDSESSION) {
                    state->shutdown=true;
                } else if (message==WM_ENDSESSION) {
                    state->shutdown=wp!=0;
                } else if (message==WM_SYSCOMMAND && (wp & 0xfff0)==quitCommand) {
                    owner->quitApplication();
                    return 0;
                } else if (message==restoreEvent && state->hidden) {
                    state->restore(*owner.get());
                    return 0;
                } else if (state->taskbar && message==state->taskbar && state->hidden) {
                    state->registered=false;
                    if (!state->addIcon()) state->restore(*owner.get());
                    return 0;
                } else if (message==trayEvent && state->registered && HIWORD(lp)==state->icon.uID) {
                    switch (LOWORD(lp)) {
                    case NIN_SELECT: case NIN_KEYSELECT: case WM_LBUTTONDBLCLK:
                        state->restore(*owner.get());
                        break;
                    case WM_CONTEXTMENU:
                        state->menu(*owner.get(),wp);
                        break;
                    }
                    return 0;
                }
            }
        } catch (...) {
            // Never let an exception cross the native window procedure.
            if (!IsWindowVisible(handle)) ShowWindow(handle,SW_SHOW);
        }
        return DefSubclassProc(handle,message,wp,lp);
    }
};

bool MainWindow::backgroundHidden() const {
    return background_ && background_->hidden;
}

bool MainWindow::presenceVisible() const {
    return !background_ || (!background_->hidden && ::IsWindowVisible(background_->window)
        && !::IsIconic(background_->window));
}

void MainWindow::setupBackground() {
    auto native=get_strong().try_as<::IWindowNative>();
    auto state=std::make_shared<Background>();
    if (!native || FAILED(native->get_WindowHandle(&state->window)) || !state->window) return;
    background_=state;
    const auto handle=state->window;
    state->taskbar=RegisterWindowMessageW(L"TaskbarCreated");
    state->attached=SetWindowSubclass(handle,Background::dispatch,subclass,reinterpret_cast<DWORD_PTR>(this))!=FALSE;
    auto& icon=state->icon;
    icon.cbSize=sizeof(icon);
    icon.hWnd=handle;
    icon.uID=1;
    icon.uFlags=NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    icon.uCallbackMessage=trayEvent;
    icon.hIcon=static_cast<HICON>(LoadImageW(GetModuleHandleW(nullptr),MAKEINTRESOURCEW(1),IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),GetSystemMetrics(SM_CYSMICON),LR_SHARED));
    wcscpy_s(icon.szTip,L"Audnext");
    if (auto menu=GetSystemMenu(handle,FALSE); menu && state->attached) {
        AppendMenuW(menu,MF_SEPARATOR,0,nullptr);
        AppendMenuW(menu,MF_STRING,quitCommand,L"退出 Audnext\tCtrl+Q");
    }
    AppWindow().Closing([weak=get_weak()](auto&&,auto&& args) {
        auto owner=weak.get();
        if (!owner || !owner->background_) return;
        auto& state=*owner->background_;
        if (state.quitting || state.shutdown || !aud_background_enabled()) return;
        args.Cancel(true);
        state.hide(*owner.get());
    });
    Microsoft::UI::Xaml::Input::KeyboardAccelerator quit;
    quit.Key(Windows::System::VirtualKey::Q);
    quit.Modifiers(Windows::System::VirtualKeyModifiers::Control);
    quit.Invoked([weak=get_weak()](auto&&,auto&& args) {
        args.Handled(true);
        if (auto owner=weak.get()) owner->quitApplication();
    });
    Root().KeyboardAccelerators().Append(quit);
}

void MainWindow::previewBackground(bool hide) {
    if (!background_ || !(siteSmoke_ || offlineSmoke_) || !aud_background_enabled()) ExitProcess(240);
    auto state=background_;
    if (hide) {
        state->hide(*this);
        if (!state->hidden && !IsIconic(state->window)) ExitProcess(241);
    } else {
        state->restore(*this);
        if (!IsWindowVisible(state->window) || state->registered) ExitProcess(242);
    }
}

void MainWindow::closeBackground() {
    if (!background_) return;
    auto state=std::move(background_);
    state->foreground();
    if (state->attached) RemoveWindowSubclass(state->window,Background::dispatch,subclass);
}

void MainWindow::quitApplication() {
    if (background_) {
        if (background_->quitting) return;
        background_->quitting=true;
        background_->foreground();
    }
    Close();
}
}
