// Each header is not supported, so each construct is kept as written.
package p with junk;
  virtual class c;
  endclass
  int   x;
endpackage
interface class ic with junk;
  pure virtual function void f();
endclass
typedef interface class fwd;
typedef class fwd2;
module n;
  virtual bus_if v;
  wire           b;
endmodule
