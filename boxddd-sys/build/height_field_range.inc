#include <math.h>

// Keep the quotient and the last valid index in double until the range is
// clipped. Even INT_MAX rounds up when converted to float.
static bool b3ClampHeightFieldRange( float lo, float hi, float scale, int cellCount, int* outMin, int* outMax )
{
	if ( cellCount <= 0 || !( scale > 0.0f ) || !isfinite( scale ) || !isfinite( lo ) || !isfinite( hi ) || hi < lo )
	{
		return false;
	}
	double dMin = floor( (double)lo / (double)scale );
	double dMax = floor( (double)hi / (double)scale );
	double dLast = (double)( cellCount - 1 );
	if ( !isfinite( dMin ) || !isfinite( dMax ) || dMax < 0.0 || dMin > dLast )
	{
		return false;
	}
	*outMin = dMin < 0.0 ? 0 : (int)dMin;
	*outMax = dMax > dLast ? cellCount - 1 : (int)dMax;
	return *outMin <= *outMax;
}

// The cast's leading corner can start or end outside the grid even when
// its swept volume intersects. Saturate each endpoint independently.
static int b3HeightFieldCastCell( double position, float scale, int cellCount )
{
	if ( cellCount <= 0 || !( scale > 0.0f ) || !isfinite( scale ) || !isfinite( position ) )
	{
		return -1;
	}
	double cell = floor( position / (double)scale );
	return cell <= 0.0 ? 0 : cell >= (double)( cellCount - 1 ) ? cellCount - 1 : (int)cell;
}
