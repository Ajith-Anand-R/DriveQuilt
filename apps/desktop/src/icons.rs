//! Crisp vector SVG icons (Lucide-compatible geometric strokes, `ISC` style) and brand logo.
//!
//! Zero emojis are used in the production UI. Every icon is rendered natively through
//! `iced::widget::svg` and tinted dynamically from design tokens.

use std::sync::OnceLock;

use iced::widget::svg::{self, Handle};
use iced::{Color, ContentFit, Element, Theme};

/// Semantic icon identifiers used across `DriveQuilt` Desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Icon {
    // Brand
    BrandLogo,
    // Navigation
    Home,
    Folder,
    FolderFilled,
    FolderOpen,
    Clock,
    Search,
    Transfer,
    HardDrive,
    Usb,
    Network,
    BarChart,
    Settings,
    SidebarToggle,
    Pin,
    Wrench,
    Desktop,
    Downloads,
    Music,
    Videos,
    // Chevrons & Arrows
    ChevronRight,
    ChevronLeft,
    ChevronDown,
    ChevronUp,
    ArrowUp,
    ArrowLeft,
    ArrowRight,
    ArrowUpDown,
    // Actions
    Plus,
    Refresh,
    Bell,
    Sun,
    Moon,
    Monitor,
    Upload,
    Download,
    Copy,
    MoveFile,
    Trash,
    Close,
    Check,
    Play,
    Pause,
    Retry,
    Eye,
    MoreVertical,
    FolderPlus,
    ListView,
    CompactList,
    GridView,
    DualPane,
    InspectorPanel,
    Edit,
    Scissors,
    ExternalLink,
    // Status & Security
    CheckCircle,
    AlertTriangle,
    AlertCircle,
    Info,
    Shield,
    Key,
    Wifi,
    WifiOff,
    Lock,
    Database,
    Layers,
    Sparkles,
    // File types
    File,
    FileText,
    FileCode,
    FileImage,
    FileVideo,
    FileAudio,
    FileArchive,
    FileSheet,
    FileLink,
    // Providers
    Cloud,
    Server,
    Globe,
    Laptop,
}

#[allow(clippy::too_many_lines)]
fn raw_svg(icon: Icon) -> &'static str {
    match icon {
        Icon::BrandLogo => {
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none">
                <path d="M10 17C10 10.9 14.9 6 21 6H35.5C39.2 6 42.7 7.8 44.8 10.9L47.1 14.2C48.8 16.7 51.6 18.2 54.6 18.2H60.5C67.4 18.2 73.7 19.7 78.8 22.3L54.2 44.2C51.5 41.9 48 40.6 44.2 40.6H10V17Z" fill="#C44816"/>
                <rect x="10" y="45" width="26.5" height="23.5" fill="#C44816"/>
                <path d="M10 73H44.2C48 73 51.5 71.7 54.2 69.4L73.5 91.5C67.1 95.3 59.3 97.4 50.8 97.4H21C14.9 97.4 10 92.5 10 86.4V73Z" fill="#C44816"/>
                <path d="M82.4 24.8C91.5 31.8 97 42.4 97 54.5C97 70.6 88.2 83.4 77.1 89.6L57.7 67.3C62.2 64.1 65 59.5 65 54.5C65 49.5 62.2 45 57.7 42.1L82.4 24.8Z" fill="#ECEFF4"/>
            </svg>"##
        }
        Icon::Home => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V19a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9.5"/><path d="M9.5 21v-6h5v6"/></svg>"#
        }
        Icon::Folder => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/></svg>"#
        }
        Icon::FolderFilled => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M2 6.75A2.75 2.75 0 0 1 4.75 4h4.1c.66 0 1.3.24 1.8.68l1.23 1.07c.19.16.43.25.68.25h6.69A2.75 2.75 0 0 1 22 8.75v8.5A2.75 2.75 0 0 1 19.25 20H4.75A2.75 2.75 0 0 1 2 17.25v-10.5Z" opacity="0.95"/></svg>"#
        }
        Icon::Usb => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="7" r="1"/><circle cx="4" cy="20" r="1"/><path d="M4.7 19.3 19 5"/><path d="m21 3-3 1 2 2Z"/><path d="M9.26 7.68 5 12l2 5"/><path d="m10 14 5 2 3.5-3.5"/><path d="m18 12 1-1 1 1-1 1Z"/></svg>"#
        }
        Icon::Network => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/></svg>"#
        }
        Icon::Pin => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#
        }
        Icon::Wrench => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/></svg>"#
        }
        Icon::Desktop => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="20" height="14" rx="2"/><line x1="8" y1="21" x2="16" y2="21"/><line x1="12" y1="17" x2="12" y2="21"/></svg>"#
        }
        Icon::Downloads => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12"/><path d="m7 10 5 5 5-5"/><path d="M5 19h14"/></svg>"#
        }
        Icon::Music | Icon::FileAudio => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>"#
        }
        Icon::Videos => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="5" width="15" height="14" rx="2"/><path d="m17 10 5-3v10l-5-3"/></svg>"#
        }
        Icon::CompactList => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><line x1="4" y1="6" x2="20" y2="6"/><line x1="4" y1="10" x2="20" y2="10"/><line x1="4" y1="14" x2="20" y2="14"/><line x1="4" y1="18" x2="20" y2="18"/></svg>"#
        }
        Icon::DualPane => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="12" y1="4" x2="12" y2="20"/></svg>"#
        }
        Icon::Edit => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 1 1 3 3L7 19l-4 1 1-4Z"/></svg>"#
        }
        Icon::Scissors => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><line x1="20" y1="4" x2="8.12" y2="15.88"/><line x1="14.47" y1="14.48" x2="20" y2="20"/><line x1="8.12" y1="8.12" x2="12" y2="12"/></svg>"#
        }
        Icon::FolderOpen => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m6 14 1.5-4.5A2 2 0 0 1 9.4 8H20a2 2 0 0 1 1.9 2.6l-1.6 5.4a2 2 0 0 1-1.9 1.4H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4l2 2h5"/></svg>"#
        }
        Icon::Clock => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/></svg>"#
        }
        Icon::Search => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.8-3.8"/></svg>"#
        }
        Icon::Transfer => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M7 16V4m0 0L3.5 7.5M7 4l3.5 3.5"/><path d="M17 8v12m0 0 3.5-3.5M17 20l-3.5-3.5"/></svg>"#
        }
        Icon::HardDrive => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="13" x2="21" y2="13"/><path d="M5.5 5h13a2 2 0 0 1 1.8 1.2L22 13v5a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-5l1.7-6.8A2 2 0 0 1 5.5 5Z"/><circle cx="7" cy="16.5" r=".8" fill="currentColor"/><circle cx="11" cy="16.5" r=".8" fill="currentColor"/></svg>"#
        }
        Icon::BarChart => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v18h18"/><rect x="7" y="12" width="3" height="6" rx="0.8"/><rect x="12" y="7" width="3" height="11" rx="0.8"/><rect x="17" y="10" width="3" height="8" rx="0.8"/></svg>"#
        }
        Icon::Settings => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.09a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"/></svg>"#
        }
        Icon::SidebarToggle => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="9" y1="4" x2="9" y2="20"/></svg>"#
        }
        Icon::ChevronRight => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>"#
        }
        Icon::ChevronLeft => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 6-6 6 6 6"/></svg>"#
        }
        Icon::ChevronDown => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"#
        }
        Icon::ChevronUp => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 15 6-6 6 6"/></svg>"#
        }
        Icon::ArrowUp => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5"/><path d="m5 12 7-7 7 7"/></svg>"#
        }
        Icon::ArrowLeft => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5"/><path d="m12 19-7-7 7-7"/></svg>"#
        }
        Icon::ArrowRight => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"#
        }
        Icon::ArrowUpDown => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>"#
        }
        Icon::Plus => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>"#
        }
        Icon::Refresh => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36L21 8"/><path d="M21 3v5h-5"/></svg>"#
        }
        Icon::Bell => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 8a6 6 0 1 1 12 0c0 7 3 8 3 8H3s3-1 3-8"/><path d="M10.3 20a2 2 0 0 0 3.4 0"/></svg>"#
        }
        Icon::Sun => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg>"#
        }
        Icon::Moon => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.8A9 9 0 1 1 11.2 3 7 7 0 0 0 21 12.8Z"/></svg>"#
        }
        Icon::Monitor => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/></svg>"#
        }
        Icon::Upload => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m17 8-5-5-5 5"/><path d="M12 3v12"/></svg>"#
        }
        Icon::Download => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/><path d="M12 15V3"/></svg>"#
        }
        Icon::Copy => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#
        }
        Icon::MoveFile => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/><path d="m8 9 4-4 4 4"/><path d="M12 5v11"/></svg>"#
        }
        Icon::Trash => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/></svg>"#
        }
        Icon::Close => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18M6 6l12 12"/></svg>"#
        }
        Icon::Check => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 5 5 9-9"/></svg>"#
        }
        Icon::Play => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 4 20 12 6 20 6 4"/></svg>"#
        }
        Icon::Pause => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>"#
        }
        Icon::Retry => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/></svg>"#
        }
        Icon::Eye => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.8-7 10-7 10 7 10 7-3.8 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/></svg>"#
        }
        Icon::MoreVertical => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="5" r="1.7"/><circle cx="12" cy="12" r="1.7"/><circle cx="12" cy="19" r="1.7"/></svg>"#
        }
        Icon::FolderPlus => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M12 11v6M9 14h6"/></svg>"#
        }
        Icon::ListView => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><circle cx="4" cy="6" r="1" fill="currentColor"/><circle cx="4" cy="12" r="1" fill="currentColor"/><circle cx="4" cy="18" r="1" fill="currentColor"/></svg>"#
        }
        Icon::GridView => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>"#
        }
        Icon::InspectorPanel => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="15" y1="4" x2="15" y2="20"/></svg>"#
        }
        Icon::ExternalLink => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><path d="M15 3h6v6"/><path d="M10 14 21 3"/></svg>"#
        }
        Icon::CheckCircle => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="m8.5 12.2 2.4 2.4 4.8-5"/></svg>"#
        }
        Icon::AlertTriangle => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.3 3.9 2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/><path d="M12 9v4M12 17h.01"/></svg>"#
        }
        Icon::AlertCircle => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 8v4M12 16h.01"/></svg>"#
        }
        Icon::Info => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 16v-4M12 8h.01"/></svg>"#
        }
        Icon::Shield => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10Z"/><path d="m9 12 2 2 4-4"/></svg>"#
        }
        Icon::Key => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="7.5" cy="15.5" r="4.5"/><path d="m10.7 12.3 9.3-9.3M17 6l3 3M14 9l2.5 2.5"/></svg>"#
        }
        Icon::Wifi => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.55a11 11 0 0 1 14 0"/><path d="M8.5 16.05a6 6 0 0 1 7 0"/><circle cx="12" cy="19.5" r="1" fill="currentColor"/></svg>"#
        }
        Icon::WifiOff => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m2 2 20 20"/><path d="M8.5 16.05a6 6 0 0 1 7 0"/><path d="M5 12.55a11 11 0 0 1 5.17-2.39"/><circle cx="12" cy="19.5" r="1" fill="currentColor"/></svg>"#
        }
        Icon::Lock => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>"#
        }
        Icon::Database => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 1.66 3.58 3 8 3s8-1.34 8-3V5"/><path d="M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/></svg>"#
        }
        Icon::Layers => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 2 7 12 12 22 7 12 2"/><path d="m2 12 10 5 10-5"/><path d="m2 17 10 5 10-5"/></svg>"#
        }
        Icon::Sparkles => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m12 3 1.9 5.8L20 11l-6.1 2.2L12 19l-1.9-5.8L4 11l6.1-2.2Z"/></svg>"#
        }
        Icon::File => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/></svg>"#
        }
        Icon::FileText => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/><path d="M8 13h8M8 17h6"/></svg>"#
        }
        Icon::FileCode => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/><path d="m10 13-2 2 2 2M14 13l2 2-2 2"/></svg>"#
        }
        Icon::FileImage => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m21 15-5-5L5 21"/></svg>"#
        }
        Icon::FileVideo => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="14" height="14" rx="2"/><path d="m17 10 4-2.5v9L17 14"/></svg>"#
        }
        Icon::FileArchive => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16M9 8h3M12 11h3M9 14h3"/></svg>"#
        }
        Icon::FileSheet => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 9h18M3 15h18M9 3v18"/></svg>"#
        }
        Icon::FileLink => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.5.5l2.5-2.5a5 5 0 0 0-7-7L11.5 5.5"/><path d="M14 11a5 5 0 0 0-7.5-.5L4 13a5 5 0 0 0 7 7l1.5-1.5"/></svg>"#
        }
        Icon::Cloud => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M17.5 19H7a4.5 4.5 0 0 1-.8-8.93A6 6 0 0 1 17.7 8.5 4 4 0 0 1 17.5 19Z"/></svg>"#
        }
        Icon::Server => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="7" rx="1.8"/><rect x="3" y="14" width="18" height="7" rx="1.8"/><circle cx="7" cy="6.5" r=".9" fill="currentColor"/><circle cx="7" cy="17.5" r=".9" fill="currentColor"/></svg>"#
        }
        Icon::Globe => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z"/></svg>"#
        }
        Icon::Laptop => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M2 20h20"/></svg>"#
        }
    }
}

/// Returns a cached SVG [`Handle`] (cheap ref-counted clone on every frame).
fn cached_handle(icon: Icon) -> Handle {
    static HANDLES: OnceLock<std::collections::HashMap<usize, Handle>> = OnceLock::new();
    let map = HANDLES.get_or_init(|| {
        let all = [
            Icon::BrandLogo,
            Icon::Home,
            Icon::Folder,
            Icon::FolderFilled,
            Icon::FolderOpen,
            Icon::Clock,
            Icon::Search,
            Icon::Transfer,
            Icon::HardDrive,
            Icon::Usb,
            Icon::Network,
            Icon::BarChart,
            Icon::Settings,
            Icon::SidebarToggle,
            Icon::Pin,
            Icon::Wrench,
            Icon::Desktop,
            Icon::Downloads,
            Icon::Music,
            Icon::Videos,
            Icon::ChevronRight,
            Icon::ChevronLeft,
            Icon::ChevronDown,
            Icon::ChevronUp,
            Icon::ArrowUp,
            Icon::ArrowLeft,
            Icon::ArrowRight,
            Icon::ArrowUpDown,
            Icon::Plus,
            Icon::Refresh,
            Icon::Bell,
            Icon::Sun,
            Icon::Moon,
            Icon::Monitor,
            Icon::Upload,
            Icon::Download,
            Icon::Copy,
            Icon::MoveFile,
            Icon::Trash,
            Icon::Close,
            Icon::Check,
            Icon::Play,
            Icon::Pause,
            Icon::Retry,
            Icon::Eye,
            Icon::MoreVertical,
            Icon::FolderPlus,
            Icon::ListView,
            Icon::CompactList,
            Icon::GridView,
            Icon::DualPane,
            Icon::InspectorPanel,
            Icon::Edit,
            Icon::Scissors,
            Icon::ExternalLink,
            Icon::CheckCircle,
            Icon::AlertTriangle,
            Icon::AlertCircle,
            Icon::Info,
            Icon::Shield,
            Icon::Key,
            Icon::Wifi,
            Icon::WifiOff,
            Icon::Lock,
            Icon::Database,
            Icon::Layers,
            Icon::Sparkles,
            Icon::File,
            Icon::FileText,
            Icon::FileCode,
            Icon::FileImage,
            Icon::FileVideo,
            Icon::FileAudio,
            Icon::FileArchive,
            Icon::FileSheet,
            Icon::FileLink,
            Icon::Cloud,
            Icon::Server,
            Icon::Globe,
            Icon::Laptop,
        ];
        all.into_iter()
            .map(|ic| (ic as usize, Handle::from_memory(raw_svg(ic).as_bytes())))
            .collect()
    });
    map.get(&(icon as usize))
        .cloned()
        .unwrap_or_else(|| Handle::from_memory(raw_svg(icon).as_bytes()))
}

/// Renders the official multi-color `DriveQuilt` quilted `D`-folder brand mark.
///
/// Uses Rust burnt-orange (`#C44816`) on the left folder-tabbed `D` and an adaptive
/// right arc (`#ECEFF4` on AMOLED dark, `#1D2126` on light) with zero old teal tiles.
#[must_use]
pub(crate) fn brand_logo<'a, M: 'a>(size: f32, dark: bool) -> Element<'a, M> {
    static DARK_HANDLE: OnceLock<Handle> = OnceLock::new();
    static LIGHT_HANDLE: OnceLock<Handle> = OnceLock::new();
    let handle = if dark {
        DARK_HANDLE
            .get_or_init(|| {
                Handle::from_memory(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none">
                        <path d="M10 17C10 10.9 14.9 6 21 6H35.5C39.2 6 42.7 7.8 44.8 10.9L47.1 14.2C48.8 16.7 51.6 18.2 54.6 18.2H60.5C67.4 18.2 73.7 19.7 78.8 22.3L54.2 44.2C51.5 41.9 48 40.6 44.2 40.6H10V17Z" fill="#C44816"/>
                        <rect x="10" y="45" width="26.5" height="23.5" fill="#C44816"/>
                        <path d="M10 73H44.2C48 73 51.5 71.7 54.2 69.4L73.5 91.5C67.1 95.3 59.3 97.4 50.8 97.4H21C14.9 97.4 10 92.5 10 86.4V73Z" fill="#C44816"/>
                        <path d="M82.4 24.8C91.5 31.8 97 42.4 97 54.5C97 70.6 88.2 83.4 77.1 89.6L57.7 67.3C62.2 64.1 65 59.5 65 54.5C65 49.5 62.2 45 57.7 42.1L82.4 24.8Z" fill="#ECEFF4"/>
                    </svg>"##
                        .as_bytes(),
                )
            })
            .clone()
    } else {
        LIGHT_HANDLE
            .get_or_init(|| {
                Handle::from_memory(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none">
                        <path d="M10 17C10 10.9 14.9 6 21 6H35.5C39.2 6 42.7 7.8 44.8 10.9L47.1 14.2C48.8 16.7 51.6 18.2 54.6 18.2H60.5C67.4 18.2 73.7 19.7 78.8 22.3L54.2 44.2C51.5 41.9 48 40.6 44.2 40.6H10V17Z" fill="#C44816"/>
                        <rect x="10" y="45" width="26.5" height="23.5" fill="#C44816"/>
                        <path d="M10 73H44.2C48 73 51.5 71.7 54.2 69.4L73.5 91.5C67.1 95.3 59.3 97.4 50.8 97.4H21C14.9 97.4 10 92.5 10 86.4V73Z" fill="#C44816"/>
                        <path d="M82.4 24.8C91.5 31.8 97 42.4 97 54.5C97 70.6 88.2 83.4 77.1 89.6L57.7 67.3C62.2 64.1 65 59.5 65 54.5C65 49.5 62.2 45 57.7 42.1L82.4 24.8Z" fill="#1D2126"/>
                    </svg>"##
                        .as_bytes(),
                )
            })
            .clone()
    };
    iced::widget::svg(handle)
        .width(size)
        .height(size)
        .content_fit(ContentFit::Contain)
        .style(|_theme: &Theme, _status| svg::Style { color: None })
        .into()
}

/// Renders a crisp tinted SVG icon at `size × size` logical pixels.
#[must_use]
pub(crate) fn icon<'a, M: 'a>(ic: Icon, size: f32, color: Color) -> Element<'a, M> {
    iced::widget::svg(cached_handle(ic))
        .width(size)
        .height(size)
        .content_fit(ContentFit::Contain)
        .style(move |_theme: &Theme, _status| svg::Style { color: Some(color) })
        .into()
}

/// Selects the appropriate vector icon for a file entry or extension.
#[must_use]
pub(crate) fn icon_for_file(name: &str, is_dir: bool, kind_label: &str) -> Icon {
    if is_dir {
        return match kind_label {
            "local_fs" | "local" | "fixed" => Icon::HardDrive,
            "removable" => Icon::Usb,
            "remote" => Icon::Network,
            "google_drive" | "gdrive" => Icon::Cloud,
            "alpha_cloud" => Icon::Layers,
            "webdav" => Icon::Globe,
            _ => Icon::FolderFilled,
        };
    }
    if kind_label == "link" || kind_label == "symlink" {
        return Icon::FileLink;
    }
    if kind_label == "vdoc" || kind_label == "virtual_doc" {
        return Icon::FileText;
    }
    let ext = crate::format::file_extension(name);
    match ext.as_deref() {
        Some("pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "log") => Icon::FileText,
        Some("csv" | "tsv" | "xls" | "xlsx" | "ods") => Icon::FileSheet,
        Some(
            "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "toml" | "yaml" | "yml" | "xml"
            | "html" | "css" | "sql" | "sh" | "ps1" | "c" | "cpp" | "go" | "java",
        ) => Icon::FileCode,
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "heic" | "avif") => {
            Icon::FileImage
        }
        Some("mp4" | "mkv" | "mov" | "avi" | "webm") => Icon::FileVideo,
        Some("mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac") => Icon::FileAudio,
        Some("zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar") => Icon::FileArchive,
        _ => Icon::File,
    }
}

/// Selects the recognizable icon for a storage provider kind.
#[must_use]
pub(crate) fn icon_for_provider(kind: &str) -> Icon {
    match kind {
        "local_fs" | "local" => Icon::Laptop,
        "google_drive" | "gdrive" => Icon::Cloud,
        "alpha_cloud" => Icon::Layers,
        "webdav" => Icon::Globe,
        _ => Icon::Server,
    }
}
