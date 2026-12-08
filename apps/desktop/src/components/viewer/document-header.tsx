import {
  FileCheck2,
  FileDown,
  FileText,
  FolderOpen,
  Layers,
  LoaderCircle,
  PanelRightClose,
  PanelRightOpen,
  Printer,
  Search,
  ShieldAlert,
  ShieldQuestion,
  SidebarClose,
  SidebarOpen,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useViewerStore } from "@/stores/viewer-store";

export function DocumentHeader() {
  const document = useViewerStore((state) => state.document);
  const verification = useViewerStore((state) => state.verification);
  const sidebarOpen = useViewerStore((state) => state.sidebarOpen);
  const inspectorOpen = useViewerStore((state) => state.inspectorOpen);
  const exporting = useViewerStore((state) => state.exporting);
  const printing = useViewerStore((state) => state.printing);
  const batchRunning = useViewerStore((state) => state.batchRunning);
  const openSelectedDocument = useViewerStore(
    (state) => state.openSelectedDocument,
  );
  const openExportDialog = useViewerStore((state) => state.openExportDialog);
  const openBatchQueue = useViewerStore((state) => state.openBatchQueue);
  const openSearch = useViewerStore((state) => state.openSearch);
  const printCurrentDocument = useViewerStore(
    (state) => state.printCurrentDocument,
  );
  const toggleSidebar = useViewerStore((state) => state.toggleSidebar);
  const toggleInspector = useViewerStore((state) => state.toggleInspector);

  const renderSignatureBadge = () => {
    if (!document || document.signatureCount === 0) {
      return null;
    }
    if (!verification) {
      return (
        <Badge variant="outline" className="mr-2 hidden xl:inline-flex">
          <ShieldQuestion className="size-3" />
          检测到 {document.signatureCount} 个签名（未验签）
        </Badge>
      );
    }
    const allIntegrity = verification.every((r) => r.integrityOk);
    const allCrypto = verification.every((r) => r.cryptoStatus === "verified");
    const allTrusted = verification.every((r) => r.trustStatus === "trusted");

    if (!allIntegrity || !allCrypto) {
      return (
        <Badge variant="destructive" className="mr-2 hidden xl:inline-flex">
          <ShieldAlert className="size-3" />
          签名校验异常
        </Badge>
      );
    }
    if (allTrusted) {
      return (
        <Badge variant="success" className="mr-2 hidden xl:inline-flex">
          <FileCheck2 className="size-3" />
          签名与证书链有效
        </Badge>
      );
    }
    return (
      <Badge variant="warning" className="mr-2 hidden xl:inline-flex">
        <FileCheck2 className="size-3" />
        数学有效 · 未核验 CA
      </Badge>
    );
  };

  return (
    <header className="window-drag-region grid h-16 shrink-0 grid-cols-[1fr_auto_1fr] items-center border-b border-border/80 bg-background/92 px-4 backdrop-blur-xl">
      <div className="flex min-w-0 items-center gap-1.5">
        <Button
          variant="ghost"
          size="icon"
          onClick={toggleSidebar}
          aria-label={sidebarOpen ? "收起导航栏" : "展开导航栏"}
          title={sidebarOpen ? "收起导航栏" : "展开导航栏"}
        >
          {sidebarOpen ? <SidebarClose /> : <SidebarOpen />}
        </Button>
        <div className="mx-0.5 h-7 w-px bg-border" />
        <Button
          variant="outline"
          size="sm"
          onClick={() => void openSelectedDocument()}
          disabled={exporting}
          className="bg-background/60"
        >
          <FolderOpen />
          打开
        </Button>
        <Button
          size="sm"
          onClick={openExportDialog}
          disabled={!document || exporting}
        >
          <FileDown />
          {exporting ? "导出中" : "导出 PDF"}
        </Button>
        <Button
          variant="outline"
          size="sm"
          onClick={() => openBatchQueue()}
          className="hidden bg-background/60 md:inline-flex"
          title="批量转换队列 (Cmd+Shift+B)"
        >
          <Layers />
          {batchRunning ? "批量转换中" : "批量"}
        </Button>
      </div>

      <div className="flex min-w-0 items-center gap-3 px-6">
        <div className="grid size-9 shrink-0 place-items-center rounded-xl bg-primary text-primary-foreground shadow-sm shadow-primary/20">
          <FileText className="size-4.5" strokeWidth={2.2} />
        </div>
        <div className="min-w-0 text-center">
          <div className="flex items-center justify-center gap-2">
            <h1 className="max-w-[340px] truncate text-sm font-semibold tracking-[-0.01em]">
              {document?.fileName ?? "OFD Manager"}
            </h1>
            {document && (
              <Badge variant="outline" className="hidden sm:inline-flex">
                OFD
              </Badge>
            )}
          </div>
          <p className="mt-0.5 truncate text-[11px] text-muted-foreground">
            {document
              ? `${document.pageCount} 页 · ${document.author ?? document.creator ?? "未知创建者"}`
              : "安全、准确地阅读与交付 OFD 版式文档"}
          </p>
        </div>
      </div>

      <div className="flex items-center justify-end gap-1">
        {renderSignatureBadge()}
        <Button
          variant="ghost"
          size="icon"
          onClick={openSearch}
          disabled={!document}
          aria-label="在文档中查找"
          title="在文档中查找 (Cmd+F)"
        >
          <Search />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={() => void printCurrentDocument()}
          disabled={!document || printing}
          aria-label="打印文档"
          title="1:1 原寸打印 (Cmd+P)"
        >
          {printing ? <LoaderCircle className="animate-spin" /> : <Printer />}
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={toggleInspector}
          aria-label={inspectorOpen ? "收起检查器" : "展开检查器"}
          title={inspectorOpen ? "收起检查器" : "展开检查器"}
        >
          {inspectorOpen ? <PanelRightClose /> : <PanelRightOpen />}
        </Button>
      </div>
    </header>
  );
}
