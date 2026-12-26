/**
 * The icon set.
 *
 * Lucide, behind names of our own: a component says what it means
 * ("trash"), and which drawing that is gets decided here once. Icons are
 * sized to the text beside them and take its colour, and every one is
 * `aria-hidden`: the word next to it, or the control's accessible name,
 * is what is read out. The rules are in `.claude/skills/taste/SKILL.md`.
 */
import {
  ArchiveRestore,
  ArrowLeft,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CircleAlert,
  Copy,
  Download,
  Ellipsis,
  EyeOff,
  File,
  FileArchive,
  FileAudio,
  FileText,
  Files,
  Folder,
  FolderInput,
  FolderOpen,
  FolderPlus,
  HardDrive,
  History,
  House,
  ImagePlus,
  Images,
  Inbox,
  Info,
  LayoutGrid,
  Library,
  Link2,
  List,
  LogOut,
  MapPin,
  Maximize2,
  Pencil,
  Play,
  Plus,
  ScanLine,
  Search,
  Settings,
  Share2,
  Smartphone,
  Sparkles,
  Star,
  Trash2,
  Tv,
  Upload,
  User,
  Users,
  X,
  type LucideIcon,
} from "lucide-react";

const ICONS = {
  home: House,
  files: Folder,
  photos: Images,
  search: Search,
  more: Ellipsis,
  folder: Folder,
  open: Maximize2,
  "folder-open": FolderOpen,
  "folder-new": FolderPlus,
  move: FolderInput,
  file: File,
  document: FileText,
  audio: FileAudio,
  archive: FileArchive,
  download: Download,
  upload: Upload,
  share: Share2,
  link: Link2,
  copy: Copy,
  history: History,
  rename: Pencil,
  trash: Trash2,
  inbox: Inbox,
  star: Star,
  "star-filled": Star,
  play: Play,
  check: Check,
  close: X,
  back: ArrowLeft,
  previous: ChevronLeft,
  next: ChevronRight,
  up: ChevronUp,
  down: ChevronDown,
  scan: ScanLine,
  place: MapPin,
  duplicate: Files,
  tv: Tv,
  settings: Settings,
  user: User,
  people: Users,
  library: Library,
  devices: HardDrive,
  backup: ArchiveRestore,
  phone: Smartphone,
  ai: Sparkles,
  info: Info,
  list: List,
  grid: LayoutGrid,
  plus: Plus,
  "album-new": ImagePlus,
  hidden: EyeOff,
  alert: CircleAlert,
  "sign-out": LogOut,
} satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof ICONS;

export function Icon({ name, className }: { name: IconName; className?: string }) {
  const Drawing = ICONS[name];

  return (
    <Drawing
      className={className}
      size="1.2em"
      strokeWidth={1.75}
      fill={name === "star-filled" ? "currentColor" : "none"}
      aria-hidden="true"
      focusable="false"
    />
  );
}
