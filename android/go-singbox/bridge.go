package main

/*
#include <stdlib.h>
typedef int (*mio_protect_fn)(int fd);
static int mio_call_protect(mio_protect_fn fn, int fd) {
    return fn ? fn(fd) : 0;
}
*/
import "C"

import (
	"context"
	"errors"
	"fmt"
	"net/netip"
	"os"
	"runtime"
	"runtime/debug"
	"sync"
	"time"
	"unsafe"

	box "github.com/sagernet/sing-box"
	"github.com/sagernet/sing-box/adapter"
	Cconst "github.com/sagernet/sing-box/constant"
	"github.com/sagernet/sing-box/include"
	"github.com/sagernet/sing-box/option"
	tun "github.com/sagernet/sing-tun"
	"github.com/sagernet/sing/common/json"
	"github.com/sagernet/sing/common/logger"
	"github.com/sagernet/sing/service"
	"github.com/sagernet/sing/service/filemanager"
	"golang.org/x/sys/unix"
)

type androidPlatform struct {
	tunFd     int
	protectFn C.mio_protect_fn
}

func (p *androidPlatform) Initialize(adapter.NetworkManager) error {
	return nil
}

func (p *androidPlatform) UsePlatformAutoDetectInterfaceControl() bool {
	return p.protectFn != nil
}

func (p *androidPlatform) AutoDetectInterfaceControl(fd int) error {
	if p.protectFn == nil {
		return nil
	}
	if C.mio_call_protect(p.protectFn, C.int(fd)) == 0 {
		return errors.New("VpnService.protect failed")
	}
	return nil
}

func (p *androidPlatform) UsePlatformInterface() bool {
	return p.tunFd >= 0
}

func (p *androidPlatform) OpenInterface(options *tun.Options, _ option.TunPlatformOptions) (tun.Tun, error) {
	if p.tunFd < 0 {
		return nil, errors.New("missing Android VPN tunnel file descriptor")
	}
	dupFd, err := unix.Dup(p.tunFd)
	if err != nil {
		return nil, fmt.Errorf("dup tun fd: %w", err)
	}
	unix.CloseOnExec(dupFd)
	opts := *options
	opts.FileDescriptor = dupFd
	opts.AutoRoute = false
	opts.StrictRoute = false
	return tun.New(opts)
}

func (*androidPlatform) ProcessPlatformOptions(option.TunPlatformOptions) error {
	return nil
}

func (*androidPlatform) UsePlatformDefaultInterfaceMonitor() bool {
	return false
}

func (*androidPlatform) CreateDefaultInterfaceMonitor(logger.Logger) tun.DefaultInterfaceMonitor {
	return nil
}

func (*androidPlatform) UsePlatformNetworkInterfaces() bool {
	return false
}

func (*androidPlatform) NetworkInterfaces() ([]adapter.NetworkInterface, error) {
	return nil, nil
}

func (*androidPlatform) UnderNetworkExtension() bool {
	return false
}

func (*androidPlatform) UnderAppStore() bool {
	return false
}

func (*androidPlatform) NetworkExtensionIncludeAllNetworks() bool {
	return false
}

func (*androidPlatform) ClearDNSCache() {}

func (*androidPlatform) RequestPermissionForWIFIState() error {
	return nil
}

func (*androidPlatform) ReadWIFIState(context.Context) adapter.WIFIState {
	return adapter.WIFIState{}
}

func (*androidPlatform) UsePlatformConnectionOwnerFinder() bool {
	return false
}

func (*androidPlatform) FindConnectionOwner(*adapter.FindConnectionOwnerRequest) (*adapter.ConnectionOwner, error) {
	return nil, errors.New("unsupported")
}

func (*androidPlatform) UsePlatformWIFIMonitor() bool {
	return false
}

func (*androidPlatform) UsePlatformNotification() bool {
	return false
}

func (*androidPlatform) SendNotification(*adapter.Notification) error {
	return nil
}

func (*androidPlatform) CancelNotification(string, int32) error {
	return nil
}

func (*androidPlatform) MyInterfaceAddress() []netip.Addr {
	return nil
}

func (*androidPlatform) UsePlatformNeighborResolver() bool {
	return false
}

func (*androidPlatform) StartNeighborMonitor(adapter.NeighborUpdateListener) error {
	return nil
}

func (*androidPlatform) CloseNeighborMonitor(adapter.NeighborUpdateListener) error {
	return nil
}

func (*androidPlatform) UsePlatformShell() bool {
	return false
}

func (*androidPlatform) CheckPlatformShell() error {
	return errors.New("unsupported")
}

func (*androidPlatform) OpenShellSession(*adapter.PlatformUser, string, []string, string, int32, int32) (adapter.ShellSession, error) {
	return nil, errors.New("unsupported")
}

func (*androidPlatform) LookupUser(string) (*adapter.PlatformUser, error) {
	return nil, errors.New("unsupported")
}

func (*androidPlatform) LookupSFTPServer() (string, error) {
	return "", errors.New("unsupported")
}

func (*androidPlatform) ReadSystemSSHHostKey() ([]byte, error) {
	return nil, errors.New("unsupported")
}

func (*androidPlatform) TailscaleHostname() string {
	return ""
}

func (*androidPlatform) UsePlatformBridge() bool {
	return false
}

func (*androidPlatform) CreateBridge(adapter.BridgeOptions) (adapter.BridgeSession, error) {
	return nil, errors.New("unsupported")
}

var (
	runtimeMu       sync.Mutex
	activeInstance  *box.Box
	activeCancel    context.CancelFunc
	versionCString  = C.CString(Cconst.Version)
)

const (
	androidSoftMemoryLimit = 45 << 20 // 45 MiB soft cap (prevents Android LMK kills under large rule-sets)
	androidGCPercent       = 50
)

func init() {
	debug.SetGCPercent(androidGCPercent)
	debug.SetMemoryLimit(androidSoftMemoryLimit)
}

func releaseMemoryToOS() {
	runtime.GC()
	debug.FreeOSMemory()
}

func stopCoreLocked() error {
	cancel := activeCancel
	inst := activeInstance
	activeCancel = nil
	activeInstance = nil
	if cancel != nil {
		cancel()
	}
	var closeErr error
	if inst != nil {
		closeErr = inst.Close()
		releaseMemoryToOS()
	}
	return closeErr
}

func startCore(configJSON string, tunFd int, dataDir string, protectFn C.mio_protect_fn) error {
	runtimeMu.Lock()
	defer runtimeMu.Unlock()

	_ = stopCoreLocked()

	if dataDir != "" {
		if err := os.MkdirAll(dataDir, 0o700); err != nil {
			return fmt.Errorf("create data dir: %w", err)
		}
		_ = os.Chdir(dataDir)
	}

	ctx, cancel := context.WithCancel(include.Context(context.Background()))
	if dataDir != "" {
		ctx = filemanager.WithDefault(ctx, dataDir, dataDir, os.Getuid(), os.Getgid())
	}

	opts, err := json.UnmarshalExtendedContext[option.Options](ctx, []byte(configJSON))
	if err != nil {
		cancel()
		return fmt.Errorf("parse sing-box config: %w", err)
	}

	plat := &androidPlatform{
		tunFd:     tunFd,
		protectFn: protectFn,
	}
	ctx = service.ContextWith[adapter.PlatformInterface](ctx, plat)
	instance, err := box.New(box.Options{
		Context: ctx,
		Options: opts,
	})
	if err != nil {
		cancel()
		return fmt.Errorf("create sing-box instance: %w", err)
	}
	if err := instance.Start(); err != nil {
		_ = instance.Close()
		cancel()
		return fmt.Errorf("start sing-box instance: %w", err)
	}

	activeCancel = cancel
	activeInstance = instance
	go func() {
		time.Sleep(1500 * time.Millisecond)
		releaseMemoryToOS()
	}()
	return nil
}

//export mio_singbox_version
func mio_singbox_version() *C.char {
	return versionCString
}

//export mio_singbox_check_config
func mio_singbox_check_config(configJSON *C.char, dataDir *C.char) *C.char {
	if configJSON == nil {
		return C.CString("missing config JSON")
	}
	ctx := include.Context(context.Background())
	if dataDir != nil {
		if dir := C.GoString(dataDir); dir != "" {
			ctx = filemanager.WithDefault(ctx, dir, dir, os.Getuid(), os.Getgid())
		}
	}
	_, err := json.UnmarshalExtendedContext[option.Options](ctx, []byte(C.GoString(configJSON)))
	if err != nil {
		return C.CString(err.Error())
	}
	return nil
}

//export mio_singbox_start
func mio_singbox_start(configJSON *C.char, tunFd C.int, dataDir *C.char, protectFn C.mio_protect_fn) *C.char {
	if configJSON == nil {
		return C.CString("missing config JSON")
	}
	dir := ""
	if dataDir != nil {
		dir = C.GoString(dataDir)
	}
	if err := startCore(C.GoString(configJSON), int(tunFd), dir, protectFn); err != nil {
		return C.CString(err.Error())
	}
	return nil
}

//export mio_singbox_stop
func mio_singbox_stop() *C.char {
	runtimeMu.Lock()
	defer runtimeMu.Unlock()
	if err := stopCoreLocked(); err != nil {
		return C.CString(err.Error())
	}
	return nil
}

//export mio_singbox_free_string
func mio_singbox_free_string(ptr *C.char) {
	if ptr != nil && ptr != versionCString {
		C.free(unsafe.Pointer(ptr))
	}
}

func main() {}
