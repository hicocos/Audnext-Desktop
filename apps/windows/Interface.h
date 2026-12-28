#pragma once
#include "pch.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>

namespace winrt::Audnext::desk {
namespace xaml = Microsoft::UI::Xaml;
using xaml::Controls::BitmapIcon;

inline xaml::Style style(wchar_t const* key) {
    return xaml::Application::Current().Resources().Lookup(box_value(hstring(key))).as<xaml::Style>();
}

inline xaml::Media::SolidColorBrush color(uint32_t rgb, uint8_t alpha = 255) {
    return xaml::Media::SolidColorBrush(Windows::UI::Color{alpha, static_cast<uint8_t>(rgb >> 16),
        static_cast<uint8_t>(rgb >> 8), static_cast<uint8_t>(rgb)});
}

inline Windows::Foundation::Uri symbol(std::wstring_view key) {
    return Windows::Foundation::Uri(hstring(L"ms-appx:///Controls/" + std::wstring(key) + L".png"));
}

inline BitmapIcon icon(std::wstring_view key, double side = 18) {
    BitmapIcon result;
    result.UriSource(symbol(key));
    result.Width(side);
    result.Height(side);
    return result;
}

// Keep full, contextual names for assistive technology. Only icon-only
// controls that need a visual hint should also opt into a short tooltip.
inline void label(xaml::FrameworkElement const& control, hstring const& name) {
    xaml::Automation::AutomationProperties::SetName(control, name);
}
inline void tip(xaml::FrameworkElement const& control, hstring const& name) {
    label(control, name);
    xaml::Controls::ToolTipService::SetToolTip(control, box_value(name));
}
}
